//! NEW-2: the typed `agents.*` client (web `apps/web/src/lib/trpc/agents.ts`).
//!
//! A team agent is a DEFINITION row, never a session: name, icon, color,
//! server-only `instructions`, `triggers` (cron schedules and named events
//! the SERVER fires), and the runner it uses (device, CLI, login, model).
//! It runs as conversation sessions, one per member, messaged with
//! `sessions.send({agentId, text})` ([`crate::sessions::SendInput`]).
//! Members read the synced `agents` shape; owners write here. `get` is the
//! only path to the instructions.
//!
//! Plain blocking calls: run them on a background executor only.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::trpc::TrpcClient;

/// One agent definition as the wire carries it (`get` adds the
/// instructions; `list` and the synced shape never do).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub id: String,
    #[serde(default)]
    pub team_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    /// Server-only; empty off `list`.
    #[serde(default)]
    pub instructions: String,
    /// `AgentTrigger[]` as is (`{id, enabled, kind: schedule, cron, tz?}` |
    /// `{id, enabled, kind: event, name}`).
    #[serde(default)]
    pub triggers: Vec<serde_json::Value>,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub cli: Option<String>,
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// #EXP-1656: the skills every run of the agent starts with (`null` =
    /// none).
    #[serde(default)]
    pub skill_ids: Option<Vec<String>>,
    /// #EXP-1793: the team MCP servers every run of the agent starts with.
    #[serde(default)]
    pub mcp_server_ids: Option<Vec<String>>,
    #[serde(default)]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub sort_order: f64,
    /// S-3: contract `agentRole` (`assistant` | `agent`); absent = `agent`.
    #[serde(default)]
    pub role: Option<String>,
    /// #EXP-1847 (agent-settings.json `voice`): the agent's own voice
    /// (`agents.get` carries it; `agents.list` does not).
    #[serde(default)]
    pub voice: Option<serde_json::Value>,
    /// #FEED-365 (agent-settings.json `repository`): the team repository
    /// its conversations start in. Server-only: `agents.get` carries it,
    /// `agents.list` and the synced shape never do.
    #[serde(default)]
    pub repository_id: Option<String>,
}

/// `{txid}` of a plain mutation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TxOutput {
    #[serde(default, alias = "txid")]
    pub tx_id: Option<i64>,
}

#[derive(Deserialize)]
struct ListResponse {
    agents: Vec<Agent>,
}

#[derive(Deserialize)]
struct AgentResponse {
    agent: Agent,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TeamIdInput<'a> {
    team_id: &'a str,
}

#[derive(Serialize)]
struct IdInput<'a> {
    id: &'a str,
}

/// `agents.list`: the team's agents (member read).
pub fn list(trpc: &TrpcClient, team_id: &str) -> Result<Vec<Agent>, ApiError> {
    let response: ListResponse = trpc.query_with_input("agents.list", &TeamIdInput { team_id })?;
    Ok(response.agents)
}

#[derive(Deserialize)]
struct MaybeAgentResponse {
    #[serde(default)]
    agent: Option<Agent>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EnsureAssistantInput<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    team_id: Option<&'a str>,
}

/// S-3 `agents.ensureAssistant`: the caller's Assistant, created on first
/// use on their newest own desktop; `None` while they have no device
/// (agent-settings.json `assistant.copy.noDevice`). #EXP-1987: a screen
/// with a current team sends it (switch off: that team's Assistant, created
/// on first use; switch on: a membership check, the answer is the member's
/// ONE Assistant); the account's Settings › Assistant sends NONE (`None`:
/// the member's Assistant whatever team is current).
pub fn ensure_assistant(trpc: &TrpcClient, team_id: Option<&str>) -> Result<Option<Agent>, ApiError> {
    let response: MaybeAgentResponse = trpc.mutation("agents.ensureAssistant", &EnsureAssistantInput { team_id })?;
    Ok(response.agent)
}

/// `agents.get`: the row with its server-only instructions (member read).
pub fn get(trpc: &TrpcClient, id: &str) -> Result<Agent, ApiError> {
    let response: AgentResponse = trpc.query_with_input("agents.get", &IdInput { id })?;
    Ok(response.agent)
}

/// `agents.create` input (owner only). `None` keys are omitted.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInput {
    pub team_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub instructions: String,
    pub triggers: Vec<serde_json::Value>,
    pub device_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// #FEED-365: the team repository its conversations start in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
}

/// `agents.create`: the new definition.
pub fn create(trpc: &TrpcClient, input: &CreateInput) -> Result<Agent, ApiError> {
    let response: AgentResponse = trpc.mutation("agents.create", input)?;
    Ok(response.agent)
}

/// `agents.update` input (owner only): unset keys are omitted;
/// `icon`/`color`/`account`/`model`/`repository_id` take `Some(None)` to
/// send `null`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInput {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triggers: Option<Vec<serde_json::Value>>,
    /// #EXP-1850: the trigger kinds `triggers` stands for (the server keeps
    /// stored triggers of every other kind).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger_kinds: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<Option<String>>,
    /// #EXP-1660: the agent page's Skills pick (`Some(vec![])` = none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_ids: Option<Vec<String>>,
    /// #EXP-1793: the agent page's MCP servers pick (`Some(vec![])` = none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_server_ids: Option<Vec<String>>,
    /// #EXP-1988 (agent-settings.json `assistant.teamPicks`): the team whose
    /// picks `skill_ids` / `mcp_server_ids` replace (Settings › Assistant's
    /// per-team sections); unset = the flat merge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick_team_id: Option<String>,
    /// #EXP-1847 (agent-settings.json `voice`): the agent's own voice; the
    /// clip is written only through its route.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoicePatch>,
    /// #FEED-365 (agent-settings.json `repository`): `Some(None)` (sent as
    /// null) clears it back to the scratch dir.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort_order: Option<f64>,
}

/// #EXP-1847 `agents.update {voice}`: an unset key is kept, `Some(None)`
/// (sent as null) clears it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoicePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake_phrase: Option<Option<String>>,
}

impl UpdateInput {
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into(), ..Self::default() }
    }

    /// #EXP-1850 (agent-settings.json): a whole-array triggers write naming
    /// every kind this client lists.
    pub fn triggers(id: impl Into<String>, triggers: Vec<serde_json::Value>) -> Self {
        Self {
            triggers: Some(triggers),
            trigger_kinds: Some(domain::contract::AGENT_TRIGGER_KIND_VALUES.iter().map(|kind| kind.to_string()).collect()),
            ..Self::new(id)
        }
    }
}

/// `agents.update`: the updated definition.
pub fn update(trpc: &TrpcClient, input: &UpdateInput) -> Result<Agent, ApiError> {
    let response: AgentResponse = trpc.mutation("agents.update", input)?;
    Ok(response.agent)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetCoordinatorInput<'a> {
    team_id: &'a str,
    agent_id: Option<&'a str>,
}

/// #EXP-1717 `agents.setCoordinator` (owner only): `agent_id` becomes the
/// team's coordinator (the previous one goes back to `agent`); `None` (sent
/// as null) = no coordinator.
pub fn set_coordinator(trpc: &TrpcClient, team_id: &str, agent_id: Option<&str>) -> Result<TxOutput, ApiError> {
    trpc.mutation("agents.setCoordinator", &SetCoordinatorInput { team_id, agent_id })
}

/// #EXP-1735 the team's lead Assistant and its member (`agents.lead`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeadRef {
    pub agent_id: String,
    pub user_id: String,
}

#[derive(Deserialize)]
struct LeadResponse {
    #[serde(default)]
    lead: Option<LeadRef>,
}

/// #EXP-1735 `agents.lead` (member read): the team's lead Assistant, or
/// `None` (a lead whose member left the team counts as none).
pub fn lead(trpc: &TrpcClient, team_id: &str) -> Result<Option<LeadRef>, ApiError> {
    let response: LeadResponse = trpc.query_with_input("agents.lead", &TeamIdInput { team_id })?;
    Ok(response.lead)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetLeadAssistantInput<'a> {
    team_id: &'a str,
    user_id: Option<&'a str>,
}

/// #EXP-1735 `agents.setLeadAssistant` (owner only): `user_id`'s Assistant
/// becomes the team's lead (created on first use; the team's coordinator
/// goes back to `agent` in the same write); `None` (sent as null) = none.
pub fn set_lead_assistant(trpc: &TrpcClient, team_id: &str, user_id: Option<&str>) -> Result<TxOutput, ApiError> {
    trpc.mutation("agents.setLeadAssistant", &SetLeadAssistantInput { team_id, user_id })
}

/// `agents.delete`: the definition and, by cascade, every conversation.
pub fn delete(trpc: &TrpcClient, id: &str) -> Result<TxOutput, ApiError> {
    trpc.mutation("agents.delete", &IdInput { id })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trpc::tests::one_shot_server;
    use crate::StaticToken;
    use std::sync::Arc;
    use std::time::Duration;

    fn client(base: &str) -> TrpcClient {
        TrpcClient::new(base, Arc::new(StaticToken("tok".to_string())))
    }

    fn request(captured: &flume::Receiver<String>) -> String {
        captured.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn list_and_get_decode_the_definitions() {
        let (base, captured) = one_shot_server(
            200,
            r##"{"result":{"data":{"agents":[{"id":"ag-1","teamId":"t-1","name":"Triage","icon":null,
                "color":"#22c55e","triggers":[{"id":"tr-1","enabled":true,"kind":"event","name":"issue.created"}],
                "deviceId":"dev-1","cli":"claude","account":null,"model":null,"ownerId":"u-1","sortOrder":1}]}}}"##,
        );
        let agents = list(&client(&base), "t-1").unwrap();
        assert_eq!(agents[0].name, "Triage");
        assert_eq!(agents[0].triggers[0]["name"], "issue.created");
        assert!(agents[0].instructions.is_empty());
        assert!(request(&captured).starts_with("GET /api/trpc/agents.list?input="));

        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"agent":{"id":"ag-1","teamId":"t-1","name":"Triage","instructions":"Keep it tidy.","repositoryId":"r-1"}}}}"#,
        );
        let agent = get(&client(&base), "ag-1").unwrap();
        assert_eq!(agent.instructions, "Keep it tidy.");
        assert_eq!(agent.repository_id.as_deref(), Some("r-1"));
        assert_eq!(agents[0].repository_id, None);
        assert!(request(&captured)
            .starts_with("GET /api/trpc/agents.get?input=%7B%22id%22%3A%22ag-1%22%7D HTTP/1.1"));
    }

    #[test]
    fn create_update_and_delete_post_their_inputs() {
        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"agent":{"id":"ag-1","teamId":"t-1","name":"Triage"},"txid":1}}}"#);
        let input = CreateInput {
            team_id: "t-1".into(),
            name: "Triage".into(),
            icon: Some("bot".into()),
            triggers: vec![serde_json::json!({"kind": "schedule", "cron": "0 9 * * 1-5"})],
            device_id: "dev-1".into(),
            repository_id: Some("r-1".into()),
            ..CreateInput::default()
        };
        assert_eq!(create(&client(&base), &input).unwrap().id, "ag-1");
        let text = request(&captured);
        assert!(text.starts_with("POST /api/trpc/agents.create HTTP/1.1"), "{text}");
        let body: serde_json::Value = serde_json::from_str(&text[text.find("\r\n\r\n").unwrap() + 4..]).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"teamId": "t-1", "name": "Triage", "icon": "bot", "instructions": "",
                "triggers": [{"kind": "schedule", "cron": "0 9 * * 1-5"}], "deviceId": "dev-1", "repositoryId": "r-1"})
        );

        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"agent":{"id":"ag-1","teamId":"t-1","name":"Docs"},"txid":2}}}"#);
        let input = UpdateInput {
            name: Some("Docs".into()),
            account: Some(None),
            model: Some(Some("opus".into())),
            ..UpdateInput::new("ag-1")
        };
        update(&client(&base), &input).unwrap();
        let text = request(&captured);
        assert!(text.starts_with("POST /api/trpc/agents.update HTTP/1.1"), "{text}");
        assert!(text.ends_with(r#"{"id":"ag-1","name":"Docs","account":null,"model":"opus"}"#), "{text}");

        // #EXP-1988: a Settings › Assistant team section's pick names its team.
        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"agent":{"id":"ag-1","teamId":"t-1","name":"Docs"},"txid":2}}}"#);
        let input = UpdateInput { skill_ids: Some(vec!["sk-1".into()]), pick_team_id: Some("t-2".into()), ..UpdateInput::new("ag-1") };
        update(&client(&base), &input).unwrap();
        let text = request(&captured);
        assert!(text.ends_with(r#"{"id":"ag-1","skillIds":["sk-1"],"pickTeamId":"t-2"}"#), "{text}");

        // #FEED-365: an explicit null clears the repository.
        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"agent":{"id":"ag-1","teamId":"t-1","name":"Docs"},"txid":2}}}"#);
        update(&client(&base), &UpdateInput { repository_id: Some(None), ..UpdateInput::new("ag-1") }).unwrap();
        let text = request(&captured);
        assert!(text.ends_with(r#"{"id":"ag-1","repositoryId":null}"#), "{text}");

        // #EXP-1850: a triggers write names every kind.
        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"agent":{"id":"ag-1","teamId":"t-1","name":"Docs"},"txid":2}}}"#);
        update(&client(&base), &UpdateInput::triggers("ag-1", vec![])).unwrap();
        let text = request(&captured);
        assert!(text.ends_with(r#"{"id":"ag-1","triggers":[],"triggerKinds":["schedule","event","record","webhook"]}"#), "{text}");

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"txid":3}}}"#);
        assert_eq!(delete(&client(&base), "ag-1").unwrap().tx_id, Some(3));
        let text = request(&captured);
        assert!(text.starts_with("POST /api/trpc/agents.delete HTTP/1.1"), "{text}");
        assert!(text.ends_with(r#"{"id":"ag-1"}"#), "{text}");
    }
}
