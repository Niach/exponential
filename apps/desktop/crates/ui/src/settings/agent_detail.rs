//! Settings → one agent's page (EXP-1294 — the Agents group lists every
//! agent root as its own nav entry; this pane is the selected one's page).
//!
//! #EXP-1846 (`fixtures/agent-settings.json` `page`): ONE page for the
//! Assistant and every team agent, each section a band over one glass
//! group: identity (icon picker, colour picker, name; the Assistant: its
//! brand mark + name); Runs on (Device, Account, Model, Repository
//! (#FEED-365, team agents only), Skills, MCP servers); Triggers (THE reusable list, [`super::agent_triggers`]: Check
//! in, then the other triggers); Voice (#EXP-1847: EVERY agent's own
//! voice, `agent-settings.json` `voice`: Language, the clip, Transcript,
//! Wake phrase; #EXP-1859: a team agent's Wake word switch, the member's
//! own `wakeAgentIds`; the Assistant's member rows follow it); the
//! Instructions card (team agents only; server-only, `agents.get`, saved on
//! blur); the owner-only "Delete agent" (team agents only). A team agent's
//! editors are its team's owners, the Assistant's its member.
//!
//! Every write is `agents.update` / `agents.delete`; icon,
//! colour, device and account save at once, the name on blur/Enter. A failed
//! write is the "Couldn't …" toast (FEED-79).
//!
//! #EXP-1629: the page is an eUI document on the native binding (genUI
//! IconPicker / ColorPicker, the row Selects with option glyphs and
//! descriptions, Textarea `row`); the pane keeps its state and writes.
//!
//! The pane is a singleton: it reads the selected `Agent(id)` from the
//! window's shared settings selection and re-points itself on agent switches,
//! flushing the previous agent's pending name and instructions first (blur
//! doesn't fire on unmount).

use std::rc::Rc;

use gpui::{div, App, AppContext as _, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window};
use gpui_component::{button::ButtonVariant, v_flex, ActiveTheme as _};
use serde_json::{json, Value};
use sync::Store;

use domain::agent_settings::{agent_account_value, validate_agent_form, AgentAccountOption, AgentForm, AGENT_SETTINGS};
use domain::apps::APPS;
use domain::rows::AgentDefRow;
use eui_gpui::binding::Binding;
use eui_gpui::host::HostPlugin;
use eui_gpui::view::SurfaceView;

use crate::native_dialog::{self, AlertSpec};
use crate::navigation::{settings_team_id, Navigation};
use crate::queries;
use crate::sidebar::RailShared;
use crate::trigger_editor;

use super::agent_doc::{account_rows, agent_mark_icon, device_row, divided, field_error, identity, instructions_caption, instructions_field, picked_repository, repository_projection, repository_row, select_row, value_row, voice_rows, Chrome, REPOSITORY};
use super::agent_triggers::{self, AgentTriggers};
use super::doc::{failed_state, path, Ink, SM};
use super::SettingsSection;

/// A fixture field's label (`agent-settings.json` `fields[key].label`).
pub(crate) fn field_label(key: &str) -> &'static str {
    AGENT_SETTINGS
        .fields
        .iter()
        .find(|field| field.key == key)
        .map(|field| field.label.as_str())
        .unwrap_or_default()
}

/// One machine an agent can run on: an own device or one shared with the
/// agent's team (the devices shape's scope). Offline rows stay listed,
/// disabled unless bound (`runsOnRowCases`).
#[derive(Clone, Debug)]
pub(crate) struct AgentDevice {
    /// The steer TEXT id (`devices.device_id`), what `sessions` rows carry.
    pub(crate) device_id: String,
    pub(crate) label: String,
    /// The stored device glyph (`contract::DEVICE_ICON_VALUES`).
    pub(crate) icon: Option<String>,
    pub(crate) server: bool,
    /// The row's `kind` (`desktop` / `server` / ...; NEW-99 Runs on).
    pub(crate) kind: Option<String>,
    pub(crate) online: bool,
    /// #EXP-2369 (cloud-device.json `devicePresence`): a cloud device that is
    /// not running: its state badge, its picker line (never `Offline`).
    pub(crate) cloud_badge: Option<domain::cloud_device::CloudBadge>,
    /// #EXP-2473 (`devicePresence.pickable`): a picker offers it (= `online`,
    /// a cloud device while a send can wake it).
    pub(crate) pickable: bool,
    /// The signed-in user's DEFAULT machine (EXP-622) — a new agent seeds to it.
    pub(crate) is_default: bool,
    /// #EXP-1849: shared with the agent's team (an app agent's slot).
    pub(crate) team_shared: bool,
    /// The agent CLIs the machine advertises.
    agents: Vec<String>,
    /// Its `agent_accounts` / `agent_usage` payloads (the account picker).
    accounts: coding::agent_accounts::AgentAccounts,
    usage: coding::agent_usage::AgentUsageMap,
    /// Its published launch defaults clamped onto a default `Settings` — its
    /// `default_agent` names the machine's LAST USED login.
    settings: coding::Settings,
}

impl AgentDevice {
    /// A machine a run can start on NOW: online with a runnable agent (the
    /// relay refuses an offline start, a signed-out machine has nothing to
    /// run) — web/iOS's start-target rule.
    pub(crate) fn can_start_now(&self) -> bool {
        self.pickable && !self.agents.is_empty()
    }
}

/// The machines an agent of `team_id` can run on, online first, then by name.
/// #EXP-2079 (agent-settings.json `assistant.chatTeams` DEVICES): `None` =
/// THE VIEWER'S OWN MACHINES, whatever teams they are shared with, and no
/// teammate's server: an Assistant's Runs on › Device and a suggestion card's
/// Start on in its conversation (its personal team is never synced, and no
/// device shared with a team is "usable" in it).
pub(crate) fn agent_devices(team_id: Option<&str>, cx: &App) -> Vec<AgentDevice> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let now_ms = chrono::Utc::now().timestamp_millis();
    let me = viewer_id(cx);
    let mut devices: Vec<AgentDevice> = store
        .collections()
        .devices
        .read(cx)
        .iter()
        // #EXP-2161 (member-space.json `listed`): a member space is never a
        // device to pick; the Assistant's bound one resolves through
        // [`space_rows`].
        .filter(|row| !row.is_space())
        // #EXP-2746: a phone runs only its on-device `local` agent, never an
        // agent's coding CLI: not a machine an agent runs on.
        .filter(|row| !row.is_phone())
        .filter(|row| {
            // #EXP-2305 (device-sharing.json `pickupCases`): the owner is
            // never restricted on their own machines; a teammate's counts
            // when shared with the team.
            let mine = me.as_deref().is_some_and(|me| row.user_id.as_deref() == Some(me));
            match team_id {
                Some(team_id) => mine || row.is_shared_with(team_id),
                None => mine,
            }
        })
        .filter_map(|row| {
            let mut device = agent_device(row, me.as_deref(), team_id, now_ms)?;
            let presence = crate::cloud_device::presence(row, device.online, cx);
            device.online = presence.online;
            device.cloud_badge = presence.badge;
            device.pickable = presence.pickable;
            Some(device)
        })
        .collect();
    devices.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.label.cmp(&b.label)));
    devices
}

/// One synced `devices` row as a Runs on machine.
fn agent_device(row: &domain::rows::DeviceRow, me: Option<&str>, team_id: Option<&str>, now_ms: i64) -> Option<AgentDevice> {
    let device_id = row.device_id.clone().filter(|id| !id.is_empty())?;
    let agents = row.agent_ids();
    // `launch_defaults` syncs as JSON that may itself be a JSON
    // string; the default agent only counts when runnable there.
    let launch_defaults = row.launch_defaults.as_ref().and_then(|value| match value {
        Value::String(raw) => serde_json::from_str::<Value>(raw).ok(),
        other => Some(other.clone()),
    });
    let mut settings = coding::Settings::default();
    if let Some(patch) = launch_defaults
        .as_ref()
        .and_then(|value| serde_json::from_value::<coding::DefaultsPatch>(value.clone()).ok())
    {
        coding::apply_defaults_patch(&mut settings, &patch);
    }
    if let Some(agent) = launch_defaults
        .as_ref()
        .and_then(|value| value.get("defaultAgent").and_then(Value::as_str))
        .filter(|agent| agents.iter().any(|id| id == agent))
        .and_then(coding::CodingAgent::parse)
    {
        settings.default_agent = agent;
    }
    Some(AgentDevice {
        label: row.label.clone().unwrap_or_else(|| device_id.clone()),
        icon: row.icon.clone(),
        server: row.is_server(),
        // #EXP-2919: a service beside the desktop app counts as one.
        kind: if row.has_desktop_app() { Some("desktop".to_string()) } else { row.kind.clone() },
        online: crate::device_settings::row_is_online(row.last_seen_at.as_deref(), now_ms),
        cloud_badge: None,
        pickable: crate::device_settings::row_is_online(row.last_seen_at.as_deref(), now_ms),
        is_default: me.is_some_and(|me| row.user_id.as_deref() == Some(me)) && row.is_default.unwrap_or(false),
        team_shared: team_id.is_some_and(|team_id| row.is_shared_with(team_id)),
        agents,
        accounts: crate::device_settings::parse_agent_map(row.agent_accounts.as_ref()),
        usage: crate::device_settings::parse_agent_map(row.agent_usage.as_ref()),
        settings,
        device_id,
    })
}

/// #EXP-2161 (web `spaceDevice`): the machine the Account and Model rows read
/// for an Assistant on a member space: the space's own row (its logins are
/// the host's), the host's logins while the space reports none yet.
pub(crate) fn space_device(space: &domain::rows::DeviceRow, host: Option<&domain::rows::DeviceRow>, me: Option<&str>, now_ms: i64) -> Option<AgentDevice> {
    let mut own = agent_device(space, me, None, now_ms)?;
    if let Some(host) = host.filter(|_| own.accounts.is_empty()).and_then(|host| agent_device(host, me, None, now_ms)) {
        own.agents = host.agents;
        own.accounts = host.accounts;
        own.usage = host.usage;
        own.settings = host.settings;
    }
    Some(own)
}

/// #EXP-2161 (web `SpacePick`): one team device of Runs on's team sections;
/// `value` names the team too (one host may be listed under several).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpacePick {
    pub(crate) value: String,
    pub(crate) label: String,
    pub(crate) icon: Option<String>,
    pub(crate) server: bool,
    /// The section's title (the team's name).
    pub(crate) section: String,
    pub(crate) team_id: String,
    pub(crate) host_device_id: String,
    pub(crate) owner_id: String,
    pub(crate) online: bool,
    pub(crate) selected: bool,
    pub(crate) disabled: bool,
}

/// #EXP-2161 (web `useSpaceRows`): the bound space and its host (resolved
/// from the RAW rows: a space is never listed), the team picks and the
/// picked one's value.
#[derive(Clone, Debug, Default)]
pub(crate) struct SpaceRows {
    pub(crate) space: Option<domain::rows::DeviceRow>,
    pub(crate) host: Option<domain::rows::DeviceRow>,
    pub(crate) picks: Vec<SpacePick>,
    pub(crate) value: Option<String>,
}

/// The picker rows of `domain::member_space::space_sections`, in order, and
/// the picked one's value (web `spacePicks`). Pure.
pub(crate) fn space_picks(rows: &[domain::rows::DeviceRow], teams: &[(String, String)], bound: Option<&str>, me: &str, now_ms: i64) -> SpaceRows {
    let devices: Vec<domain::member_space::SpaceDevice> = rows
        .iter()
        .filter_map(|row| {
            Some(domain::member_space::SpaceDevice {
                row_id: row.id.clone(),
                device_id: row.device_id.clone().filter(|id| !id.is_empty())?,
                user_id: row.user_id.clone().unwrap_or_default(),
                label: row.label.clone().unwrap_or_default(),
                online: crate::device_settings::row_is_online(row.last_seen_at.as_deref(), now_ms),
                assistant_team_ids: row.assistant_team_ids.clone(),
                space_host_id: row.space_host_id.clone().filter(|id| !id.is_empty()),
            })
        })
        .collect();
    let sections = domain::member_space::space_sections(&devices, teams, bound, me);
    let picks: Vec<SpacePick> = sections
        .iter()
        .flat_map(|section| {
            section.rows.iter().map(move |row| {
                let host = rows.iter().find(|device| {
                    device.device_id.as_deref() == Some(row.id.as_str()) && device.user_id.as_deref() != Some(me) && device.is_assistant_team(&section.team_id)
                });
                let online = host.is_some_and(|host| crate::device_settings::row_is_online(host.last_seen_at.as_deref(), now_ms));
                SpacePick {
                    value: format!("{}:{}", section.team_id, row.id),
                    label: if row.label.is_empty() { row.id.clone() } else { row.label.clone() },
                    icon: host.and_then(|host| host.icon.clone()),
                    server: host.is_none_or(|host| host.is_server()),
                    section: section.title.clone(),
                    team_id: section.team_id.clone(),
                    host_device_id: row.id.clone(),
                    owner_id: host.and_then(|host| host.user_id.clone()).unwrap_or_default(),
                    online,
                    selected: row.selected,
                    disabled: row.disabled,
                }
            })
        })
        .collect();
    let space = rows.iter().find(|row| bound.is_some() && row.device_id.as_deref() == bound && row.is_space()).cloned();
    let host = space.as_ref().and_then(|space| rows.iter().find(|row| Some(row.id.as_str()) == space.space_host_id.as_deref()).cloned());
    let picked: Vec<&SpacePick> = picks.iter().filter(|pick| pick.selected).collect();
    let value = picked
        .iter()
        .find(|pick| space.as_ref().and_then(|space| space.space_team_id.as_deref()) == Some(pick.team_id.as_str()))
        .or(picked.first())
        .map(|pick| pick.value.clone());
    SpaceRows { space, host, picks, value }
}

/// The member's teams as Settings › Assistant lists them (by name,
/// case-insensitive, then id; a personal team never syncs).
pub(crate) fn member_teams(cx: &App) -> Vec<(String, String)> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let mut teams: Vec<(String, String)> = store.collections().teams_sorted(cx).into_iter().map(|team| (team.id, team.name)).collect();
    teams.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then_with(|| a.0.cmp(&b.0)));
    teams
}

/// [`space_picks`] over the synced rows.
pub(crate) fn space_rows(bound: Option<&str>, cx: &App) -> SpaceRows {
    let Some(store) = Store::try_global(cx) else {
        return SpaceRows::default();
    };
    let Some(me) = viewer_id(cx) else {
        return SpaceRows::default();
    };
    let rows: Vec<domain::rows::DeviceRow> = store.collections().devices.read(cx).iter().cloned().collect();
    space_picks(&rows, &member_teams(cx), bound, &me, chrono::Utc::now().timestamp_millis())
}

/// The signed-in member's user id (under test, the bench's stand-in:
/// headless has no account).
fn viewer_id(cx: &App) -> Option<String> {
    #[cfg(test)]
    if let Some(id) = SHOT_VIEWER.with(|viewer| viewer.borrow().clone()) {
        return Some(id);
    }
    queries::active_account(cx).map(|account| account.user_id)
}

#[cfg(test)]
thread_local! {
    /// The bench's signed-in member ([`viewer_id`]).
    pub(crate) static SHOT_VIEWER: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// A user's display name (name, else email).
fn user_name(user_id: &str, cx: &App) -> String {
    Store::try_global(cx)
        .and_then(|store| store.collections().users.read(cx).get(user_id).cloned())
        .and_then(|user| user.name.filter(|name| !name.is_empty()).or(user.email))
        .unwrap_or_default()
}

/// #EXP-2161 (web `useSpaceWaiting`): how often a space that is not let in
/// yet is read again.
const SPACE_WAITING_INTERVAL: std::time::Duration = std::time::Duration::from_secs(15);

/// The device a NEW agent seeds to: the caller's default machine, else the
/// only candidate. Several machines and no default leave the pick explicit.
pub(crate) fn seed_device(devices: &[AgentDevice]) -> Option<String> {
    devices
        .iter()
        .find(|device| device.is_default)
        .or(match devices {
            [only] => Some(only),
            _ => None,
        })
        .map(|device| device.device_id.clone())
}

/// Every signed-in login `device` reports, across its agents, its last used
/// login first; a machine that reports none offers one unpinned row per
/// runnable agent, so the row never goes empty.
pub(crate) fn account_options(device: &AgentDevice) -> Vec<coding::AccountOption> {
    let advertised: Vec<coding::CodingAgent> =
        device.agents.iter().filter_map(|id| coding::CodingAgent::parse(id)).collect();
    let available = if advertised.is_empty() {
        domain::contract::CODING_AGENT_VALUES
            .iter()
            .filter_map(|id| coding::CodingAgent::parse(id))
            .collect()
    } else {
        advertised
    };
    crate::launch_options::machine_account_options(
        &device.accounts,
        &device.usage,
        &device.settings,
        &available,
    )
}

/// The account row's current option through THE rule
/// (`domain::agent_settings::agent_account_value`, EXP-1306): the stored
/// profile (of the agent's CLI when it names one), else that CLI's first
/// login, else the machine's last used login, else the first. Only REPORTED
/// logins count — the agent-named unpinned rows of a machine that reports
/// none are no login, so the row reads "Last used" instead.
pub(crate) fn current_account<'a>(
    options: &'a [coding::AccountOption],
    account: Option<&str>,
    cli: Option<&str>,
) -> Option<&'a coding::AccountOption> {
    let logins: Vec<&coding::AccountOption> = options.iter().filter(|option| !option.id.is_empty()).collect();
    let rows: Vec<AgentAccountOption> = logins
        .iter()
        .map(|option| AgentAccountOption {
            id: option.id.clone(),
            agent: option.agent.id().to_string(),
            email: option.email.clone(),
            is_last_used: option.is_last_used,
        })
        .collect();
    let value = agent_account_value(&rows, account, cli)?;
    logins
        .into_iter()
        .find(|option| option.agent.id() == value.agent && option.email == value.email)
}

/// `domain::agent_settings::runs_on_rows` over the page's (already
/// NEW-99-filtered) devices: THE Runs on rows ×4.
fn runs_on_rows_of(devices: &[AgentDevice], bound: Option<&str>) -> Vec<domain::agent_settings::RunsOnRow> {
    let triples: Vec<(&str, Option<&str>, bool)> =
        // #EXP-2473: a cloud device by `devicePresence.pickable` (a failed one
        // is disabled), never the Offline line.
        devices.iter().map(|device| (device.device_id.as_str(), device.kind.as_deref(), device.pickable)).collect();
    domain::agent_settings::runs_on_rows(&triples, bound, false)
}

/// THE device picker over `devices` behind a picker-row trigger (the
/// composer's rows, each machine by its own glyph). Shared with the New agent
/// page ([`super::new_agent`]).
pub(crate) fn device_picker_control(
    prefix: &'static str,
    devices: &[AgentDevice],
    picked: Option<String>,
    on_pick: Rc<dyn Fn(String, &mut Window, &mut App)>,
    cx: &App,
) -> gpui::AnyElement {
    let label = picked
        .as_deref()
        .map(|id| {
            devices
                .iter()
                .find(|device| device.device_id == id)
                .map(|device| device.label.clone())
                // A bound device that isn't synced here (a teammate's
                // private machine) keeps its raw id rather than vanishing.
                .unwrap_or_else(|| id.to_string())
        })
        .unwrap_or_else(|| "Select device…".to_string());
    let trigger = trigger_editor::picker_trigger(format!("{prefix}-device").into(), label, cx)
        .into_any_element();
    // THE rows (`runsOnRowCases`, web `deviceRows`): offline = `Offline`,
    // disabled unless picked; an unmatched pick leads by its raw id.
    let rows: Vec<crate::picker::device_picker::DevicePickerDevice> = runs_on_rows_of(devices, picked.as_deref())
        .into_iter()
        .map(|row| {
            let device = devices.iter().find(|device| device.device_id == row.id);
            crate::picker::device_picker::DevicePickerDevice {
                name: device.map(|device| device.label.clone()).unwrap_or_else(|| row.id.clone()),
                icon: device.and_then(|device| device.icon.clone()),
                server: device.is_some_and(|device| device.server),
                id: row.id,
                // #EXP-2369: a cloud device by its state names it.
                description: device.and_then(|device| device.cloud_badge.as_ref()).map(|badge| badge.label.clone()).or(row.description),
                disabled: row.disabled,
                badge: None,
            }
        })
        .collect();
    crate::picker::deferred(move |window, cx| {
        crate::picker::device_picker::device_picker(
            &rows,
            picked,
            trigger,
            Rc::new(move |next: Vec<String>, window: &mut Window, cx: &mut App| {
                if let Some(device_id) = next.into_iter().next() {
                    on_pick(device_id, window, cx);
                }
            }),
        )
        .id(SharedString::from(format!("{prefix}-device-picker")))
        .render(window, cx)
    })
    .into_any_element()
}

/// Fire-and-forget agent write off the foreground; the synced row's echo
/// repaints, a rejection is the "Couldn't <verb> <thing>" toast.
fn spawn_agent_write<F, T>(cx: &mut App, verb: &'static str, thing: &'static str, call: F)
where
    F: FnOnce(&api::TrpcClient) -> Result<T, api::ApiError> + Send + 'static,
    T: Send + 'static,
{
    let Some(trpc) = queries::trpc_client(cx) else {
        log::warn!("[ui] agent write skipped: no signed-in account");
        return;
    };
    cx.spawn(async move |cx| {
        let result = cx.background_executor().spawn(async move { call(&trpc) }).await;
        if let Err(err) = result {
            let _ = cx.update(|cx| crate::action_error::failed_action_err(verb, thing, &err, cx));
        }
    })
    .detach();
}

fn update_agent(cx: &mut App, verb: &'static str, thing: &'static str, input: api::agents::UpdateInput) {
    spawn_agent_write(cx, verb, thing, move |trpc| api::agents::update(trpc, &input));
}

/// The server-only instructions of the selected agent.
enum InstructionsLoad {
    Loading,
    /// Loaded; the text the server holds (a blur saves only a change).
    Ready(String),
    /// The read failed (the section shows its Retry).
    Failed,
}

/// #EXP-1629: the page is an eUI document on the native binding; the pane
/// keeps its state and writes, the document draws it (`/pane`).
pub struct AgentDetailPane {
    nav: Entity<Navigation>,
    /// The window's settings selection (`None` headless: a fixed agent).
    shared: Option<Entity<RailShared>>,
    /// The name field's live text (the document's); `None` = untouched since
    /// the agent was loaded.
    name_draft: Option<String>,
    /// The instructions field's live text while it differs from the read.
    instructions_draft: Option<String>,
    /// The agent the fields were last seeded from — a selection switch
    /// flushes the previous agent's pending edits, then re-seeds.
    loaded_agent: Option<String>,
    load: InstructionsLoad,
    /// #FEED-365 (agent-settings.json `repository`): the team agent's
    /// repository, server-only, read with the instructions (`agents.get`);
    /// a pick shows at once and reverts when the write fails.
    repository_id: Option<String>,
    /// The newest repository pick (last write wins).
    repository_write: u64,
    /// The form's own validation message (INVALID INPUT, FEED-79).
    error: Option<SharedString>,
    /// #EXP-1846: THE trigger list's state (a whole-array write in flight).
    triggers: AgentTriggers,
    /// Monotonic guard: a stale instructions read must not clobber a newer one.
    generation: u64,
    /// S-3: the Assistant page's Voice section = THE Voice settings block
    /// (`voice_prefs`, its own document), drawn after this page's.
    voice: Option<Entity<super::voice_prefs::VoicePrefsPane>>,
    /// #EXP-1732: THE gear's page in a session screen's pane: this agent,
    /// whatever the settings selection says.
    fixed_agent: Option<String>,
    /// #EXP-1793 (agent-settings.json `mcpRow`): the agent's team's MCP
    /// servers (`mcpServers.list`, server-only: never a shape) and the team
    /// they were asked for.
    /// #EXP-1988: per team (Settings › Assistant reads every team's).
    mcp: std::collections::HashMap<String, Vec<api::mcp_servers::McpServerListEntry>>,
    mcp_requested: std::collections::HashSet<String>,
    /// #EXP-1988 (`assistant.teamPicks`): the teams (id, name) whose
    /// sections the document was built with (Settings › Assistant only).
    doc_teams: Vec<(String, String)>,
    /// #EXP-1847: the Voice rows' typed text (`None` = the resolved value),
    /// the wake phrase's inline error, a clip upload / removal in flight and
    /// the wake placeholder the mounted tree was built with.
    transcript_draft: Option<String>,
    wake_draft: Option<String>,
    wake_invalid: Option<String>,
    clip_busy: bool,
    wake_placeholder: String,
    /// #EXP-2976: the look `root` is written in.
    light: bool,
    /// #EXP-1847: the member's voice settings (`voice.get`, once per page),
    /// every agent's voice fallback, as on web; `None` until they landed
    /// (the settings this IDE last received stand in).
    member_voice: Option<etalk::voice::VoiceSettings>,
    member_voice_requested: bool,
    /// #EXP-1859: the Wake word row's refusal (`voice.wakeAgent`'s
    /// BAD_REQUEST, or `wake_toggle`'s own), inline until the next flip, and
    /// the newest flip (last write wins).
    wake_word_error: Option<String>,
    wake_word_write: u64,
    /// #EXP-1849 (apps.json `agentSlot`): THE app agent's slot, the App
    /// settings' Agent group (`Some(editor)`): only the Runs on rows, the
    /// device = `Each member's own device` or a team-shared one.
    slot: Option<bool>,
    /// #EXP-2161 (web `useSpaceWaiting`): the bound space's `memberSpaces.mine`
    /// poll (keyed by the space's row id) and whether it waits for this
    /// member's approval (the space id it does).
    space_poll: Option<(String, gpui::Task<()>)>,
    space_waiting: Option<String>,
    binding: Entity<Binding<Value>>,
    /// `None` headless (#EDE-359: eDE's Settings window draws [`Self::root`]).
    view: Option<Entity<SurfaceView>>,
    /// The document as last built (a renamed agent, the Assistant's teams
    /// rebuild it).
    root: Value,
    /// The bench's owner flag (headless has no signed-in member).
    #[cfg(test)]
    shot_owner: Option<bool>,
    /// The bench's frames left to run a pressed popup's fade on.
    #[cfg(test)]
    shot_settle: u8,
    _subscriptions: Vec<Subscription>,
}

/// The data-model path the pane's projection is written at.
const PATH: &str = "/pane";

impl AgentDetailPane {
    pub fn new(nav: Entity<Navigation>, shared: Entity<RailShared>, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        Self::mount(nav, Some(shared), false, Some(window), cx)
    }

    /// #EDE-359: the page of `agent_id` with no window: eDE's Settings
    /// window draws [`Self::root`], its events come back through
    /// [`Self::plugin`].
    pub(crate) fn headless(agent_id: String, nav: Entity<Navigation>, cx: &mut gpui::Context<Self>) -> Self {
        let mut pane = Self::mount(nav, None, false, None, cx);
        pane.fixed_agent = Some(agent_id);
        pane
    }

    /// The page's plugin under its binding: the IDE's, and the name and
    /// instructions edits.
    pub(crate) fn plugin(&self, cx: &mut gpui::Context<Self>) -> Rc<dyn HostPlugin> {
        Rc::new(PanePlugin { pane: cx.weak_entity(), inner: super::doc::ide_plugin() })
    }

    pub(crate) fn binding(&self) -> &Entity<Binding<Value>> {
        &self.binding
    }

    /// The document now.
    pub(crate) fn root(&self) -> &Value {
        &self.root
    }

    fn mount(nav: Entity<Navigation>, shared: Option<Entity<RailShared>>, slot: bool, window: Option<&mut Window>, cx: &mut gpui::Context<Self>) -> Self {
        let collections = Store::global(cx).collections().clone();
        let mut subscriptions = vec![
            cx.observe(&nav, |_, _, cx| cx.notify()),
            cx.observe(&collections.agents, |_, _, cx| cx.notify()),
            cx.observe(&collections.devices, |_, _, cx| cx.notify()),
            // #EXP-1660: the Skills row names the team's skills.
            cx.observe(&collections.skills, |_, _, cx| cx.notify()),
            // #FEED-365: the Repository row lists the team's repositories.
            cx.observe(&collections.repositories, |_, _, cx| cx.notify()),
        ];
        if let Some(shared) = &shared {
            subscriptions.push(cx.observe(shared, |_, _, cx| cx.notify()));
        }
        let pane = cx.weak_entity();
        let handle = window.as_ref().map(|window| window.window_handle());
        let binding = cx.new(|_| {
            let mut binding = Binding::new(PATH, Value::Null, |state: &Value, _| state.clone());
            binding.set_toasts(Rc::new(super::doc::IdeToasts));
            for name in ["icon", "color", "device", "account", "skills", "mcpServers", TEAM_SKILLS, TEAM_MCP_SERVERS, "model", REPOSITORY, "retry", "delete", "voiceLanguage", "voiceClip", "voiceClipRemove", "voiceWakeWord"].into_iter().chain(agent_triggers::ACTIONS) {
                let pane = pane.clone();
                binding.on_action(name, move |_, event, cx| {
                    let context = event.context.clone();
                    let payload = event.payload.clone().unwrap_or(Value::Null);
                    let pane = pane.clone();
                    // Deferred: the binding is mid-update and these write it.
                    cx.defer(move |cx| match handle {
                        Some(handle) => {
                            let _ = handle.update(cx, |_, window, cx| {
                                let _ = pane.update(cx, |pane, cx| pane.action(name, &context, &payload, Some(window), cx));
                            });
                        }
                        None => {
                            let _ = pane.update(cx, |pane, cx| pane.action(name, &context, &payload, None, cx));
                        }
                    });
                    None
                });
            }
            binding
        });
        let plugin: Rc<dyn HostPlugin> = Rc::new(PanePlugin { pane: cx.weak_entity(), inner: super::doc::ide_plugin() });
        let wake_placeholder = domain::agent_settings::agent_wake_phrase_placeholder("");
        let (surface_id, root) = if slot {
            ("settings-app-agent", slot_document(&Ink::of(cx)))
        } else {
            (SURFACE_ID, document(&Ink::of(cx), &Chrome::of(cx), &wake_placeholder, &[]))
        };
        let view = window.map(|window| super::doc::mount_with(surface_id, root.clone(), &binding, plugin, true, window, cx));
        Self {
            nav,
            shared,
            name_draft: None,
            instructions_draft: None,
            loaded_agent: None,
            load: InstructionsLoad::Loading,
            repository_id: None,
            repository_write: 0,
            error: None,
            triggers: AgentTriggers::default(),
            generation: 0,
            voice: None,
            fixed_agent: None,
            mcp: Default::default(),
            mcp_requested: Default::default(),
            doc_teams: Vec::new(),
            transcript_draft: None,
            wake_draft: None,
            wake_invalid: None,
            clip_busy: false,
            wake_placeholder,
            light: theme::is_light(),
            member_voice: None,
            member_voice_requested: false,
            wake_word_error: None,
            wake_word_write: 0,
            slot: slot.then_some(false),
            space_poll: None,
            space_waiting: None,
            binding,
            view,
            root,
            #[cfg(test)]
            shot_owner: None,
            #[cfg(test)]
            shot_settle: 0,
            _subscriptions: subscriptions,
        }
    }

    /// #EXP-1732: the page of `agent_id` as THE gear opens it in a session
    /// screen's pane (an agent's, the Assistant's conversation).
    pub(crate) fn for_agent(agent_id: String, nav: Entity<Navigation>, shared: Entity<RailShared>, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut pane = Self::new(nav, shared, window, cx);
        pane.fixed_agent = Some(agent_id);
        pane
    }

    /// #EXP-1849 (apps.json `agentSlot`): the App settings' Agent group over
    /// the app's agent `agent_id`; read-only until [`Self::set_slot_editor`].
    pub(crate) fn for_app_slot(agent_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let nav = crate::navigation::nav_for_window(window, cx);
        let shared = crate::sidebar::rail_shared_for_window(window, cx);
        let mut pane = Self::mount(nav, Some(shared), true, Some(window), cx);
        pane.fixed_agent = Some(agent_id);
        pane
    }

    /// #EXP-1849: the slot's editors = the app's creator and the team's
    /// owners (the app pane's `can_manage`).
    pub(crate) fn set_slot_editor(&mut self, editor: bool, cx: &mut gpui::Context<Self>) {
        if self.slot.is_some() && self.slot != Some(editor) {
            self.slot = Some(editor);
            cx.notify();
        }
    }

    /// The bench's page of `agent_id` (its row seeded into the store).
    #[cfg(test)]
    pub(crate) fn for_shots(agent_id: &str, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let nav = crate::navigation::nav_for_window(window, cx);
        let shared = crate::sidebar::rail_shared_for_window(window, cx);
        Self::for_agent(agent_id.to_string(), nav, shared, window, cx)
    }

    /// The bench's press on a document node (a headless click never
    /// reaches an eUI popup), its popup's enter fade run out.
    #[cfg(test)]
    pub(crate) fn press_for_shots(&mut self, id: &str, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.view.clone().expect("the bench's view").update(cx, |view, cx| {
            // The bench's click (today's pane's) may already have opened it.
            if view.layers().is_empty() {
                let index = view.index_of(id).expect("the pressed node");
                view.press(index, window, cx);
            }
            view.advance_clock(std::time::Duration::from_millis(500), cx);
        });
        self.shot_settle = 4;
        cx.notify();
    }

    /// The bench's Assistant page with its Voice block loaded.
    #[cfg(test)]
    pub(crate) fn show_voice(&mut self, shot: super::voice_prefs::VoiceShot, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let voice = self.voice.get_or_insert_with(|| cx.new(|cx| super::voice_prefs::VoicePrefsPane::assistant(window, cx))).clone();
        voice.update(cx, |voice, cx| voice.show(shot, cx));
        cx.notify();
    }

    /// The page in a pinned state: `owner`, and the instructions read
    /// (`None` = still loading, `Some(Err)` = failed).
    #[cfg(test)]
    pub(crate) fn show(&mut self, owner: bool, instructions: Option<Result<String, ()>>, cx: &mut gpui::Context<Self>) {
        self.shot_owner = Some(owner);
        self.loaded_agent = self.fixed_agent.clone();
        self.load = match instructions {
            None => InstructionsLoad::Loading,
            Some(Ok(text)) => InstructionsLoad::Ready(text),
            Some(Err(())) => InstructionsLoad::Failed,
        };
        cx.notify();
    }

    /// Whether the viewer edits `agent` (`page` EDITORS: a team agent's
    /// team owners, the Assistant's member; the bench pins it).
    fn editor(&self, agent: &AgentDefRow, team_id: &str, cx: &App) -> bool {
        #[cfg(test)]
        if let Some(owner) = self.shot_owner {
            return owner;
        }
        if let Some(editor) = self.slot {
            return editor;
        }
        agent_triggers::editor_of(agent, team_id, cx)
    }

    /// The selected agent id from the shared settings selection. S-3: the
    /// Voice section (tray / meeting links) resolves to the viewer's
    /// Assistant, as `first_agent_resolved` does for the screen.
    fn selected_agent_id(&self, cx: &App) -> Option<String> {
        if let Some(agent_id) = &self.fixed_agent {
            return Some(agent_id.clone());
        }
        match self.shared.as_ref()?.read(cx).settings_section() {
            SettingsSection::Agent(id) => Some(id),
            SettingsSection::Voice => settings_team_id(&self.nav, cx)
                .and_then(|team_id| crate::session_data::my_assistant(&team_id, cx))
                .map(|assistant| assistant.id),
            _ => None,
        }
    }

    /// Re-seed the fields when the selected agent changes, flushing the
    /// PREVIOUS agent's pending name and instructions first.
    fn sync_selected_agent(&mut self, agent: &AgentDefRow, cx: &mut gpui::Context<Self>) {
        if self.loaded_agent.as_deref() == Some(agent.id.as_str()) {
            return;
        }
        if self.loaded_agent.is_some() {
            self.commit_rename(cx);
            self.commit_instructions(cx);
        }
        self.loaded_agent = Some(agent.id.clone());
        self.error = None;
        self.name_draft = None;
        self.instructions_draft = None;
        self.repository_id = None;
        self.transcript_draft = None;
        self.wake_draft = None;
        self.wake_invalid = None;
        // A new agent (the Assistant after the move too) re-reads every
        // team's MCP servers.
        self.mcp_requested.clear();
        self.wake_word_error = None;
        self.fetch_instructions(cx);
    }

    /// `agents.get` — the ONLY instructions path (never synced).
    fn fetch_instructions(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(agent_id) = self.loaded_agent.clone() else {
            return;
        };
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        self.load = InstructionsLoad::Loading;
        self.generation += 1;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { api::agents::get(&trpc, &agent_id) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return; // superseded by a newer read
                }
                this.load = match result {
                    Ok(details) => {
                        this.repository_id = details.repository_id.filter(|id| !id.is_empty());
                        InstructionsLoad::Ready(details.instructions)
                    }
                    Err(err) => {
                        log::warn!("[ui] agents.get failed: {err}");
                        InstructionsLoad::Failed
                    }
                };
                this.instructions_draft = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// #FEED-365: an owner's Repository pick: shown at once, written with
    /// `agents.update {repositoryId}` (null clears), reverted with the
    /// "Couldn't change" toast when it fails (a newer pick wins).
    fn pick_repository(&mut self, agent_id: String, next: Option<String>, cx: &mut gpui::Context<Self>) {
        if self.repository_id == next {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        let previous = std::mem::replace(&mut self.repository_id, next.clone());
        self.repository_write += 1;
        let write = self.repository_write;
        cx.notify();
        let input = api::agents::UpdateInput { repository_id: Some(next), ..api::agents::UpdateInput::new(agent_id.clone()) };
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { api::agents::update(&trpc, &input) }).await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(agent) => {
                    if this.repository_write == write && this.loaded_agent.as_deref() == Some(agent_id.as_str()) {
                        this.repository_id = agent.repository_id.filter(|id| !id.is_empty());
                        cx.notify();
                    }
                }
                Err(err) => {
                    if this.repository_write == write && this.loaded_agent.as_deref() == Some(agent_id.as_str()) {
                        this.repository_id = previous;
                        cx.notify();
                    }
                    crate::action_error::failed_action_err("change", "the agent's repository", &err, cx);
                }
            });
        })
        .detach();
    }

    /// #EXP-1793: one `mcpServers.list` per team (it carries the viewer's
    /// own connection to each server, which greys the rows).
    fn ensure_mcp_loaded(&mut self, team_id: &str, cx: &mut gpui::Context<Self>) {
        if team_id.is_empty() || self.mcp_requested.contains(team_id) {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        self.mcp_requested.insert(team_id.to_string());
        let team = team_id.to_string();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn({
                    let team = team.clone();
                    async move { api::mcp_servers::list(&trpc, &team) }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.mcp_requested.contains(team.as_str()) {
                    return;
                }
                match loaded {
                    Ok(entries) => {
                        this.mcp.insert(team, entries);
                    }
                    Err(err) => log::debug!("[ui] mcpServers.list for the agent page: {err}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// #EXP-2161: read `memberSpaces.mine` while the bound space `space_id`
    /// is not `ready` (every [`SPACE_WAITING_INTERVAL`]); another space (or
    /// none) drops the poll.
    fn ensure_space_poll(&mut self, space_id: Option<String>, cx: &mut gpui::Context<Self>) {
        if self.space_poll.as_ref().map(|(id, _)| id) == space_id.as_ref() {
            return;
        }
        self.space_waiting = None;
        let Some(space_id) = space_id else {
            self.space_poll = None;
            return;
        };
        let Some(trpc) = queries::trpc_client(cx) else {
            self.space_poll = None;
            return;
        };
        let trpc = std::sync::Arc::new(trpc);
        let id = space_id.clone();
        let task = cx.spawn(async move |this, cx| loop {
            let answer = cx.background_executor().spawn({
                let trpc = trpc.clone();
                async move { api::member_spaces::mine(&trpc) }
            });
            let answer = answer.await;
            let status = match &answer {
                Ok(mine) => mine.space.as_ref().filter(|space| space.space_id == id).map(|space| space.status.clone()),
                Err(err) => {
                    log::debug!("[ui] memberSpaces.mine: {err}");
                    Some(String::new())
                }
            };
            let ready = status.as_deref() == Some("ready");
            let waiting = status.as_deref() == Some("waiting");
            let alive = this
                .update(cx, |this, cx| {
                    // An error keeps what was shown.
                    if answer.is_ok() {
                        let next = waiting.then(|| id.clone());
                        if this.space_waiting != next {
                            this.space_waiting = next;
                            cx.notify();
                        }
                    }
                })
                .is_ok();
            if !alive || ready {
                return;
            }
            cx.background_executor().timer(SPACE_WAITING_INTERVAL).await;
        });
        self.space_poll = Some((space_id, task));
    }

    /// #EXP-2161: a team device picked on Runs on: the confirm
    /// (`copy.pick*`), then `memberSpaces.request`.
    fn confirm_space_pick(pick: SpacePick, window: Option<&mut Window>, cx: &mut App) {
        let owner = user_name(&pick.owner_id, cx);
        let Some(window) = window else {
            // #EDE-359: eDE's Settings window asks it.
            #[cfg(target_os = "linux")]
            {
                let (title, body) = domain::member_space::pick_prompt(&pick.label, &owner);
                let ok = domain::member_space::MEMBER_SPACE.copy.pick_confirm.clone();
                let (host, team) = (pick.host_device_id.clone(), pick.team_id.clone());
                crate::ede_docs::confirm(&title, &body, &ok, false, Box::new(move |cx| spawn_agent_write(cx, "save", "the device", move |trpc| api::member_spaces::request(trpc, &host, &team))), cx);
            }
            return;
        };
        let spec = crate::member_spaces::pick_alert(&pick.label, &owner, move |cx| {
            let (host, team) = (pick.host_device_id.clone(), pick.team_id.clone());
            spawn_agent_write(cx, "save", "the device", move |trpc| api::member_spaces::request(trpc, &host, &team));
        });
        native_dialog::open_alert(window, cx, spec);
    }

    /// The bench's member space waiting for approval (headless has no server).
    #[cfg(test)]
    pub(crate) fn seed_space_waiting_for_shots(&mut self, space_row_id: &str, cx: &mut gpui::Context<Self>) {
        self.space_poll = Some((space_row_id.to_string(), gpui::Task::ready(())));
        self.space_waiting = Some(space_row_id.to_string());
        cx.notify();
    }

    /// The bench's team MCP servers (headless has no server).
    #[cfg(test)]
    pub(crate) fn seed_mcp_for_shots(&mut self, team_id: &str, entries: Vec<api::mcp_servers::McpServerListEntry>, cx: &mut gpui::Context<Self>) {
        self.mcp_requested.insert(team_id.to_string());
        self.mcp.insert(team_id.to_string(), entries);
        cx.notify();
    }

    /// #EXP-1793: the team's MCP servers as the page offers them (team list
    /// order), `[]` until the list landed.
    fn team_mcp(&self, team_id: &str) -> &[api::mcp_servers::McpServerListEntry] {
        self.mcp.get(team_id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// #EXP-1988 (`teamPicks.pickAgentCases`): the agent `team_id`'s section
    /// of Settings › Assistant edits: the viewer's Assistant the team lists,
    /// else the page's.
    fn section_agent(&self, page: &AgentDefRow, team_id: &str, cx: &App) -> AgentDefRow {
        let me = queries::active_account(cx).map(|account| account.user_id);
        let team_ids = crate::session_data::synced_team_ids(cx);
        let team_ids: Vec<&str> = team_ids.iter().map(String::as_str).collect();
        let agents = Store::global(cx).collections().agents.read(cx);
        domain::agent_settings::assistant_pick_agent(agents.iter(), team_id, &team_ids, me.as_deref(), Some(page.id.as_str()))
            .and_then(|id| agents.get(id).cloned())
            .unwrap_or_else(|| page.clone())
    }

    /// #EXP-1988: a pick in `team_id`'s section writes that team's new pick
    /// only (`agents.update {id: the section's agent, pickTeamId}`).
    fn pick_for_team(&mut self, name: &str, page: &AgentDefRow, team_id: &str, value: &str, window: Option<&mut Window>, cx: &mut gpui::Context<Self>) {
        let agent = self.section_agent(page, team_id, cx);
        if !self.editor(&agent, team_id, cx) {
            return;
        }
        let ids: Vec<String> = value.split(',').filter(|id| !id.is_empty()).map(str::to_string).collect();
        let team = Some(team_id.to_string());
        if name == TEAM_SKILLS {
            // The team's rows only, list order.
            let (rows, _) = queries::team_skills(cx, team_id);
            let picked: Vec<String> = rows.iter().filter(|skill| ids.contains(&skill.id)).map(|skill| skill.id.clone()).collect();
            update_agent(cx, "change", "the Assistant's skills", api::agents::UpdateInput { skill_ids: Some(picked), pick_team_id: team, ..api::agents::UpdateInput::new(agent.id) });
            return;
        }
        let entries = self.team_mcp(team_id);
        let blocked_new = ids.iter().any(|id| {
            !agent.mcp_server_ids.contains(id) && entries.iter().any(|entry| &entry.config.id == id && crate::launch_options::mcp_block_reason(&entry.connection).is_some())
        });
        if blocked_new {
            // THE connect link: that team's Settings › MCP servers (the
            // app's window; eDE's Settings has no MCP page yet).
            let Some(window) = window else { return };
            crate::navigation::open_settings(window, cx, Some(team_id.to_string()));
            crate::sidebar::select_settings_section(window, cx, SettingsSection::Mcp);
            cx.notify();
            return;
        }
        let mut picked: Vec<String> = entries.iter().filter(|entry| ids.contains(&entry.config.id)).map(|entry| entry.config.id.clone()).collect();
        picked.truncate(domain::agent_settings::MCP_ROW_MAX);
        update_agent(cx, "change", "the Assistant's MCP servers", api::agents::UpdateInput { mcp_server_ids: Some(picked), pick_team_id: team, ..api::agents::UpdateInput::new(agent.id) });
    }

    /// #EXP-1988: one team section's rows as the document binds them
    /// (`/pane/teamPicks/<key>`): THE skills and MCP servers rows over that
    /// team's lists and its section agent's picks.
    fn project_team(&self, page: &AgentDefRow, team_id: &str, cx: &App) -> Value {
        let agent = self.section_agent(page, team_id, cx);
        let owner = self.editor(&agent, team_id, cx);
        let (rows, _) = queries::team_skills(cx, team_id);
        let entries = self.team_mcp(team_id);
        // Shown while the team has a server (a pick names one of the list's).
        let mcp_shown = !entries.is_empty();
        let mut picks = picks_projection(&agent, &rows, entries, owner, mcp_shown);
        picks["skills"]["pick"] = json!(owner);
        picks["skills"]["read"] = json!(!owner);
        picks
    }

    /// The form as it stands, for the fixture's validation.
    fn form(&self, agent: Option<&AgentDefRow>) -> AgentForm {
        let saved = match &self.load {
            InstructionsLoad::Ready(text) => text.clone(),
            _ => String::new(),
        };
        AgentForm {
            name: self.name_draft.clone().unwrap_or_else(|| agent.and_then(|agent| agent.name.clone()).unwrap_or_default()),
            device_id: agent.and_then(|agent| agent.device_id.clone()),
            instructions: self.instructions_draft.clone().unwrap_or(saved),
        }
    }

    /// The first fixture error of `field`, if the form has one.
    fn field_error(&self, field: &str, agent: Option<&AgentDefRow>) -> Option<String> {
        validate_agent_form(&self.form(agent)).into_iter().find(|error| error.field == field).map(|error| error.message)
    }

    /// `agents.update({name})` when the drafted name is valid and differs
    /// from the synced row (keyed on the LOADED agent).
    fn commit_rename(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(agent_id) = self.loaded_agent.clone() else {
            return;
        };
        let Some(agent) = crate::session_data::agent_def(&agent_id, cx) else {
            return;
        };
        let Some(drafted) = self.name_draft.as_deref().map(str::trim).map(str::to_string) else {
            return;
        };
        if let Some(message) = self.field_error("identity", Some(&agent)) {
            self.error = Some(message.into());
            cx.notify();
            return;
        }
        if agent.name.as_deref() == Some(drafted.as_str()) {
            return;
        }
        self.error = None;
        cx.notify();
        update_agent(cx, "rename", "the agent", api::agents::UpdateInput { name: Some(drafted), ..api::agents::UpdateInput::new(agent_id) });
    }

    /// `agents.update({instructions})` when the text changed since the
    /// read (never before it landed: a blur then would blank them).
    fn commit_instructions(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(agent_id) = self.loaded_agent.clone() else {
            return;
        };
        let InstructionsLoad::Ready(saved) = &self.load else {
            return;
        };
        let Some(agent) = crate::session_data::agent_def(&agent_id, cx) else {
            return;
        };
        // #EXP-1439: an Assistant runs on the built-in prompt; `agents.update`
        // refuses its instructions (`copy.promptFixed`), so never send them.
        if agent.is_assistant() {
            return;
        }
        let Some(drafted) = self.instructions_draft.clone() else {
            return;
        };
        if let Some(message) = self.field_error("instructions", Some(&agent)) {
            self.error = Some(message.into());
            cx.notify();
            return;
        }
        if &drafted == saved {
            return;
        }
        self.load = InstructionsLoad::Ready(drafted.clone());
        self.instructions_draft = None;
        self.error = None;
        cx.notify();
        update_agent(cx, "save", "the instructions", api::agents::UpdateInput { instructions: Some(drafted), ..api::agents::UpdateInput::new(agent_id) });
    }

    /// A field's edit (the plugin's): the live text, and on commit (blur /
    /// Enter) its save.
    fn edited(&mut self, field: &str, value: String, commit: bool, cx: &mut gpui::Context<Self>) {
        match field {
            "name" => {
                self.name_draft = Some(value);
                if commit {
                    self.commit_rename(cx);
                }
            }
            "instructions" => {
                self.instructions_draft = Some(value);
                if commit {
                    self.commit_instructions(cx);
                }
            }
            "voiceTranscript" | "voiceWakePhrase" => self.edited_voice(field, value, commit, cx),
            _ => {}
        }
    }

    /// #EXP-1847: `voice.get`, once per page (a failed read keeps the
    /// settings this IDE last received; the next page asks again).
    fn ensure_member_voice(&mut self, cx: &mut gpui::Context<Self>) {
        if self.member_voice_requested {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        self.member_voice_requested = true;
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { api::voice::voice_get(&trpc) }).await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(settings) => {
                    this.member_voice = Some(settings);
                    cx.notify();
                }
                Err(err) => log::debug!("[ui] voice.get for the agent page: {err}"),
            });
        })
        .detach();
    }

    /// The bench's member voice settings (headless has no server).
    #[cfg(test)]
    pub(crate) fn seed_member_voice_for_shots(&mut self, settings: etalk::voice::VoiceSettings, cx: &mut gpui::Context<Self>) {
        self.member_voice_requested = true;
        self.member_voice = Some(settings);
        cx.notify();
    }

    /// #EXP-1847: the agent's resolved voice (`agentVoiceOf`) against the
    /// member's voice settings (`voice.get`; until it landed, the settings
    /// this IDE last received).
    fn resolved_voice(&self, agent: &AgentDefRow, cx: &App) -> domain::agent_settings::ResolvedAgentVoice {
        let member = self.member_voice.clone().unwrap_or_else(|| etalk_gpui::speak_replies::settings(cx));
        let member = domain::agent_settings::MemberVoice {
            language: member.language(),
            voice_file: &member.voice_file,
            voice_transcript: &member.voice_transcript,
            wake_phrase: &member.wake_phrase,
        };
        domain::agent_settings::agent_voice_of(Some(&agent.role), agent.name.as_deref().unwrap_or_default(), &agent.voice, &member)
    }

    /// The member's voice settings (`voice.get`; until it landed, the
    /// settings this IDE last received).
    fn member_settings(&self, cx: &App) -> etalk::voice::VoiceSettings {
        self.member_voice.clone().unwrap_or_else(|| etalk_gpui::speak_replies::settings(cx))
    }

    /// #EXP-1859 (`voice.wake` `wakeRow`): the `wake-word` row of `agent`
    /// and its detail while it listens (the Assistant's row's `wakeDetail`).
    fn wake_word_row(&self, agent: &AgentDefRow, cx: &App) -> (domain::agent_settings::WakeRow, Option<String>) {
        let settings = self.member_settings(cx);
        let rows = synced_agents(cx);
        let agents: Vec<domain::agent_settings::WakeAgent<'_>> = rows.iter().map(domain::agent_settings::WakeAgent::of).collect();
        let input = wake_input(&settings);
        let row = domain::agent_settings::wake_row(&input, &agents, &agent.id);
        let listening = row.on && domain::agent_settings::wake_listeners(&input, &agents).iter().any(|listener| listener.agent_id == agent.id);
        let detail = listening.then(|| super::voice_prefs::wake_word_detail(&settings, cx)).flatten();
        (row, detail)
    }

    /// #EXP-1859: a flip of the `wake-word` row = `voice.wakeAgent`, through
    /// `wake_toggle` first: its refusal shows inline and is never sent; else
    /// the flip shows at once, the stored settings adopt (and reach this
    /// IDE's voice), a BAD_REQUEST reverts with its copy inline, any other
    /// failure reverts and toasts.
    fn flip_wake_word(&mut self, agent_id: String, on: bool, cx: &mut gpui::Context<Self>) {
        use domain::agent_settings::{wake_toggle, WakeAgent, WakeRefusal};
        let previous = self.member_settings(cx);
        let rows = synced_agents(cx);
        let agents: Vec<WakeAgent<'_>> = rows.iter().map(WakeAgent::of).collect();
        let toggle = wake_toggle(&wake_input(&previous), &agents, &agent_id, on);
        match toggle.error {
            Some(WakeRefusal::Invalid(message)) => {
                self.wake_word_error = Some(message);
                cx.notify();
                return;
            }
            Some(WakeRefusal::NotFound) => {
                crate::action_error::failed_action("change", "the wake word", None, cx);
                return;
            }
            None => {}
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        let mut next = previous.clone();
        next.wake_word = toggle.wake_word;
        next.wake_agent_ids = toggle.wake_agent_ids;
        self.member_voice = Some(next);
        self.wake_word_error = None;
        self.wake_word_write += 1;
        let write = self.wake_word_write;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { api::voice::voice_wake_agent(&trpc, &agent_id, on) }).await;
            let _ = this.update(cx, |this, cx| {
                let newest = this.wake_word_write == write;
                match result {
                    Ok(stored) => {
                        if newest {
                            this.member_voice = Some(stored.clone());
                            crate::talk_host::set_voice_settings(stored, cx);
                        }
                    }
                    Err(err) => {
                        if newest {
                            this.member_voice = Some(previous);
                        }
                        if err.trpc_code() == Some("BAD_REQUEST") {
                            this.wake_word_error = Some(err.user_message());
                        } else {
                            crate::action_error::failed_action_err("change", "the wake word", &err, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// #EXP-1847: a Transcript / Wake phrase edit (THE input rule ×4 as it
    /// is typed); a commit saves a change (`agents.update {voice}`, blank =
    /// null), a too-short wake phrase stays inline and is never sent.
    fn edited_voice(&mut self, field: &str, value: String, commit: bool, cx: &mut gpui::Context<Self>) {
        let wake = field == "voiceWakePhrase";
        let limits = &domain::agent_settings::AGENT_VOICE.limits;
        let value = etalk::voice::voice_text_input(&value, if wake { limits.wake_phrase } else { limits.transcript });
        if wake {
            self.wake_invalid = None;
            self.wake_draft = Some(value.clone());
        } else {
            self.transcript_draft = Some(value.clone());
        }
        cx.notify();
        if !commit {
            return;
        }
        let Some(agent) = self.loaded_agent.clone().and_then(|id| crate::session_data::agent_def(&id, cx)) else {
            return;
        };
        let team_id = agent.team_id.clone().or_else(|| settings_team_id(&self.nav, cx)).unwrap_or_default();
        if !self.editor(&agent, &team_id, cx) {
            return;
        }
        let trimmed = value.trim().to_string();
        if wake {
            if let Some(invalid) = etalk::voice::wake_phrase_error(&trimmed) {
                self.wake_invalid = Some(invalid);
                return;
            }
        }
        let resolved = self.resolved_voice(&agent, cx);
        let current = if wake { &resolved.wake_phrase } else { &resolved.transcript };
        if trimmed == current.trim() {
            return;
        }
        let next = (!trimmed.is_empty()).then_some(trimmed);
        let patch = if wake {
            api::agents::VoicePatch { wake_phrase: Some(next), ..Default::default() }
        } else {
            api::agents::VoicePatch { transcript: Some(next), ..Default::default() }
        };
        update_agent(cx, "save", "the agent's voice", api::agents::UpdateInput { voice: Some(patch), ..api::agents::UpdateInput::new(agent.id) });
    }

    /// #EXP-1847: the clip row's press: the host's file picker (one file),
    /// then the upload.
    fn pick_voice_clip(&mut self, agent_id: String, cx: &mut gpui::Context<Self>) {
        if self.clip_busy {
            return;
        }
        let receiver = crate::file_picker::prompt_for_paths(cx, gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(domain::agent_settings::AGENT_VOICE.copy.clip_upload.clone().into()),
        });
        cx.spawn(async move |this, cx| {
            // Receiver error = dialog dismissed/unsupported; None = cancelled.
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.upload_voice_clip(agent_id, path, cx));
        })
        .detach();
    }

    /// One multipart `file` (a WAV, `clipUpload`) to the agent's clip
    /// route; the shape echoes the new clip. A refused file or a failed
    /// upload toasts (`copy.errors`), the latter with a Retry.
    fn upload_voice_clip(&mut self, agent_id: String, path: std::path::PathBuf, cx: &mut gpui::Context<Self>) {
        if self.clip_busy {
            return;
        }
        let Some(transport) = queries::http_attachment_transport(cx) else {
            crate::action_error::failed_action("upload", "the voice clip", None, cx);
            return;
        };
        self.clip_busy = true;
        cx.notify();
        let (send_agent, send_path) = (agent_id.clone(), path.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (filename, content_type, bytes) = crate::markdown::image_paste::read_any_file(&send_path)?;
                    if let Some(refusal) = domain::agent_settings::agent_voice_clip_refusal(&filename, &content_type, bytes.len() as u64) {
                        return Err(anyhow::anyhow!(refusal));
                    }
                    let accept = &domain::agent_settings::AGENT_VOICE.clip_upload.accept;
                    let content_type = if accept.iter().any(|accepted| accepted.eq_ignore_ascii_case(&content_type)) { content_type } else { accept[0].clone() };
                    transport.upload_agent_voice_clip(&send_agent, &filename, &content_type, &bytes).map(|_| ())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.clip_busy = false;
                if let Err(err) = result {
                    log::warn!("[ui] voice clip upload failed: {err}");
                    let message = err.to_string();
                    let errors = &domain::agent_settings::AGENT_VOICE.copy.errors;
                    if message == errors.clip_type || message == errors.clip_size {
                        crate::action_error::failed_action("upload", "the voice clip", Some(message), cx);
                    } else {
                        let pane = cx.entity().downgrade();
                        crate::action_error::failed_action_with_retry(
                            "upload",
                            "the voice clip",
                            crate::action_error::description_of(&message),
                            move |_, cx| {
                                let _ = pane.update(cx, |this, cx| this.upload_voice_clip(agent_id.clone(), path.clone(), cx));
                            },
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The clip's Remove: `DELETE` on its route; the echo clears the row.
    fn remove_voice_clip(&mut self, agent_id: String, cx: &mut gpui::Context<Self>) {
        if self.clip_busy {
            return;
        }
        let Some(transport) = queries::http_attachment_transport(cx) else {
            crate::action_error::failed_action("remove", "the voice clip", None, cx);
            return;
        };
        self.clip_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let send_agent = agent_id.clone();
            let result = cx.background_executor().spawn(async move { transport.delete_agent_voice_clip(&send_agent) }).await;
            let _ = this.update(cx, |this, cx| {
                this.clip_busy = false;
                if let Err(err) = result {
                    log::warn!("[ui] voice clip removal failed: {err}");
                    let pane = cx.entity().downgrade();
                    crate::action_error::failed_action_with_retry(
                        "remove",
                        "the voice clip",
                        crate::action_error::description_of(&err.to_string()),
                        move |_, cx| {
                            let _ = pane.update(cx, |this, cx| this.remove_voice_clip(agent_id.clone(), cx));
                        },
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The Delete confirm: the fixture's `deleteConfirm`, a Danger answer
    /// (Return lands on Cancel). The nav clamps the stale `Agent(id)` away on
    /// the sessions delta.
    fn open_delete_dialog(agent_id: String, window: Option<&mut Window>, cx: &mut App) {
        let Some(window) = window else {
            // #EDE-359: eDE's Settings window asks it.
            #[cfg(target_os = "linux")]
            {
                let message = AGENT_SETTINGS.copy.delete_confirm.clone();
                crate::ede_docs::confirm(field_label("delete"), &message, "Delete", true, Box::new(move |cx| spawn_agent_write(cx, "delete", "the agent", move |trpc| api::agents::delete(trpc, &agent_id))), cx);
            }
            return;
        };
        let spec = AlertSpec::new(field_label("delete"), AGENT_SETTINGS.copy.delete_confirm.clone(), "Delete").ok_variant(ButtonVariant::Danger).on_ok(move |_, cx| {
            let agent_id = agent_id.clone();
            spawn_agent_write(cx, "delete", "the agent", move |trpc| api::agents::delete(trpc, &agent_id));
            true
        });
        native_dialog::open_alert(window, cx, spec);
    }

    /// The machines the page offers: every team machine; the Assistant's
    /// (NEW-99 `runsOnCases`) desktops only, a bound non-desktop kept.
    fn devices(&self, agent: &AgentDefRow, team_id: &str, cx: &App) -> Vec<AgentDevice> {
        // #EXP-2079 (`deviceCases`): the viewer's own Assistant runs on their
        // own machines, whatever teams those are shared with.
        let me = viewer_id(cx);
        let own = agent.is_assistant() && me.is_some() && agent.owner_id == me;
        let all = agent_devices((!own).then_some(team_id), cx);
        // #EXP-1849: an app agent's slot = a device shared with the team.
        if self.slot.is_some() {
            return all.into_iter().filter(|device| device.team_shared).collect();
        }
        if !agent.is_assistant() {
            return all;
        }
        let kept = domain::agent_settings::runs_on_device_ids(all.iter().map(|device| (device.device_id.as_str(), device.kind.as_deref())), agent.device_id.as_deref(), true)
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        all.iter().filter(|device| kept.contains(&device.device_id)).cloned().collect()
    }

    /// The machine the Account and Model rows read: the bound one, or
    /// (#EXP-2161) the Assistant's member space ([`space_device`]).
    fn bound_device(&self, agent: &AgentDefRow, devices: &[AgentDevice], cx: &App) -> Option<AgentDevice> {
        let bound = agent.device_id.as_deref().filter(|id| !id.is_empty())?;
        if agent.is_assistant() && self.slot.is_none() {
            let spaces = space_rows(Some(bound), cx);
            if let Some(space) = spaces.space.as_ref() {
                let me = viewer_id(cx);
                return space_device(space, spaces.host.as_ref(), me.as_deref(), chrono::Utc::now().timestamp_millis());
            }
        }
        devices.iter().find(|device| device.device_id == bound).cloned()
    }

    /// A document action.
    fn action(&mut self, name: &str, context: &Value, payload: &Value, mut window: Option<&mut Window>, cx: &mut gpui::Context<Self>) {
        let Some(agent) = self.selected_agent_id(cx).and_then(|id| crate::session_data::agent_def(&id, cx)) else {
            return;
        };
        let agent_id = agent.id.clone();
        let team_id = agent.team_id.clone().or_else(|| settings_team_id(&self.nav, cx)).unwrap_or_default();
        let editor = self.editor(&agent, &team_id, cx);
        // #EXP-1846: THE trigger list's own actions.
        if agent_triggers::ACTIONS.contains(&name) {
            // #EDE-359: eDE's page draws no trigger list (its dialogs are the app's).
            if let Some(window) = window {
                agent_triggers::handle(self, |pane| &mut pane.triggers, name, agent_triggers::ListTarget::Agent(agent_id), editor, context, payload, window, cx);
            }
            return;
        }
        // #EXP-1859: the Wake word row is the MEMBER's own setting: every
        // member flips it, on a team agent's page.
        if name == "voiceWakeWord" {
            if let Some(on) = payload.get("checked").and_then(Value::as_bool).filter(|_| !agent.is_assistant()) {
                self.flip_wake_word(agent_id, on, cx);
            }
            return;
        }
        // A member reads every row.
        if !editor && name != "retry" {
            return;
        }
        // #FEED-247: a popup opening or closing fires `change` too, with no
        // value: never a pick.
        let picked = super::doc::picked_value(payload).is_some();
        let value = super::doc::picked_value(payload).unwrap_or_default().to_string();
        // #EXP-2161 (member-space.json UI ×4): the Assistant's Runs on: a team
        // device confirms first (`memberSpaces.request`), the bound space's
        // own row is no change.
        if name == "device" && picked && agent.is_assistant() && self.slot.is_none() {
            let spaces = space_rows(agent.device_id.as_deref().filter(|id| !id.is_empty()), cx);
            if let Some(pick) = spaces.picks.iter().find(|pick| pick.value == value).cloned() {
                if !pick.selected {
                    Self::confirm_space_pick(pick, window.as_deref_mut(), cx);
                }
                return;
            }
            if spaces.space.as_ref().and_then(|space| space.device_id.as_deref()) == Some(value.as_str()) {
                return;
            }
        }
        match name {
            TEAM_SKILLS | TEAM_MCP_SERVERS if picked => {
                if let Some(team_id) = context.get("teamId").and_then(Value::as_str) {
                    let team_id = team_id.to_string();
                    self.pick_for_team(name, &agent, &team_id, &value, window.as_deref_mut(), cx);
                }
            }
            "icon" if !value.is_empty() => update_agent(cx, "change", "the agent's icon", api::agents::UpdateInput { icon: Some(Some(value)), ..api::agents::UpdateInput::new(agent_id) }),
            "color" if !value.is_empty() => update_agent(cx, "change", "the agent's color", api::agents::UpdateInput { color: Some(Some(value)), ..api::agents::UpdateInput::new(agent_id) }),
            // A machine re-binds the agent and drops its account pin (a
            // profile id is device-local, EXP-995).
            // #EXP-1849: `Each member's own device` empties an app agent's slot.
            "device" if self.slot.is_some() && value == EACH_MEMBER => {
                if agent.device_id.as_deref().is_some_and(|id| !id.is_empty()) {
                    update_agent(cx, "change", "the agent's device", api::agents::UpdateInput { device_id: Some(String::new()), ..api::agents::UpdateInput::new(agent_id) })
                }
            }
            "device" if !value.is_empty() && agent.device_id.as_deref() != Some(value.as_str()) => {
                update_agent(cx, "change", "the agent's device", api::agents::UpdateInput { device_id: Some(value), account: Some(None), ..api::agents::UpdateInput::new(agent_id) })
            }
            "account" if picked => {
                let devices = self.devices(&agent, &team_id, cx);
                let options = self.bound_device(&agent, &devices, cx).as_ref().map(account_options).unwrap_or_default();
                if let Some(option) = options.iter().find(|option| option.account_option_key() == value) {
                    update_agent(cx, "change", "the agent's account", api::agents::UpdateInput { account: Some(option.wire_account()), ..api::agents::UpdateInput::new(agent_id) });
                }
            }
            "skills" if picked => {
                let ids: Vec<String> = value.split(',').filter(|id| !id.is_empty()).map(str::to_string).collect();
                update_agent(cx, "change", "the agent's skills", api::agents::UpdateInput { skill_ids: Some(ids), ..api::agents::UpdateInput::new(agent_id) });
            }
            // #EXP-1793 (agent-settings.json `mcpRow`): THE composer's MCP
            // servers rows: a server the viewer has not connected opens
            // Settings > MCP servers to connect instead of toggling.
            "mcpServers" if picked => {
                let entries = self.team_mcp(&team_id);
                let ids: Vec<String> = value.split(',').filter(|id| !id.is_empty()).map(str::to_string).collect();
                let blocked_new = ids.iter().any(|id| {
                    !agent.mcp_server_ids.contains(id)
                        && entries.iter().any(|entry| &entry.config.id == id && crate::launch_options::mcp_block_reason(&entry.connection).is_some())
                });
                if blocked_new {
                    let Some(window) = window else { return };
                    crate::navigation::navigate(window, cx, crate::navigation::Screen::Settings);
                    crate::sidebar::select_settings_section(window, cx, SettingsSection::Mcp);
                    cx.notify();
                    return;
                }
                // Team list order; at most `mcpRow.max`.
                let mut picked: Vec<String> = entries.iter().filter(|entry| ids.contains(&entry.config.id)).map(|entry| entry.config.id.clone()).collect();
                picked.truncate(domain::agent_settings::MCP_ROW_MAX);
                update_agent(cx, "change", "the agent's MCP servers", api::agents::UpdateInput { mcp_server_ids: Some(picked), ..api::agents::UpdateInput::new(agent_id) });
            }
            // #FEED-365: team agents only (never the Assistant, never an
            // app's agent slot).
            REPOSITORY if picked && !agent.is_assistant() && self.slot.is_none() => {
                self.pick_repository(agent_id, picked_repository(&value), cx);
            }
            "model" if !value.is_empty() && agent.model.as_deref() != Some(value.as_str()) => {
                update_agent(cx, "change", "the agent's model", api::agents::UpdateInput { model: Some(Some(value)), ..api::agents::UpdateInput::new(agent_id) })
            }
            // #EXP-1847: the agent's own voice.
            "voiceLanguage" if picked && !value.is_empty() && value != self.resolved_voice(&agent, cx).language => {
                let patch = api::agents::VoicePatch { language: Some(Some(value)), ..Default::default() };
                update_agent(cx, "save", "the agent's voice", api::agents::UpdateInput { voice: Some(patch), ..api::agents::UpdateInput::new(agent_id) })
            }
            "voiceClip" => self.pick_voice_clip(agent_id, cx),
            "voiceClipRemove" if agent.voice.clip_id.is_some() => self.remove_voice_clip(agent_id, cx),
            "retry" => self.fetch_instructions(cx),
            "delete" => Self::open_delete_dialog(agent_id, window, cx),
            _ => {}
        }
    }

    /// The page as the document binds it.
    fn project(&self, agent: &AgentDefRow, team_id: &str, cx: &App) -> Value {
        let owner = self.editor(agent, team_id, cx);
        let assistant = agent.is_assistant();
        let defaults = &domain::session_tree::CHATS_LIST.agent_defaults;
        let devices = self.devices(agent, team_id, cx);
        // THE device picker: each machine by its glyph, offline ones say so;
        // a bound device that isn't synced here keeps its raw id.
        // THE rows (`runsOnRowCases`, web `deviceRows`): offline ones say so
        // and are disabled unless bound; a bound device that isn't synced
        // here leads by its raw id.
        let bound_device = agent.device_id.as_deref().filter(|id| !id.is_empty());
        // #EXP-2161 (member-space.json UI ×4): the Assistant's own machines,
        // then one section per team with opted-in hosts of others, headed by
        // the team's name; the bound space shows as its host's row.
        let own_assistant = assistant && self.slot.is_none();
        let spaces = if own_assistant { space_rows(bound_device, cx) } else { SpaceRows::default() };
        let on_space = spaces.space.is_some() || bound_device.is_some_and(|id| own_assistant && id.starts_with(domain::member_space::MEMBER_SPACE.device_id_prefix.as_str()));
        let own_bound = if on_space { None } else { bound_device };
        let mut device_options: Vec<Value> = runs_on_rows_of(&devices, own_bound)
            .into_iter()
            .map(|row| {
                let Some(device) = devices.iter().find(|device| device.device_id == row.id) else {
                    return json!({"label": row.id, "value": row.id});
                };
                let mut option = json!({"label": device.label, "value": device.device_id, "icon": crate::icons::device_icon_name(device.icon.as_deref(), device.server)});
                if let Some(description) = row.description {
                    option["description"] = json!(description);
                }
                if row.disabled {
                    option["disabled"] = json!(true);
                }
                option
            })
            .collect();
        // #EXP-1849 (apps.json `agentSlot`): the slot picker = `Each member's
        // own device`, then the team-shared devices (offline ones disabled);
        // Account and Model only while a device is set.
        let slot = self.slot.is_some();
        if slot {
            device_options.insert(0, json!({"label": APPS.agent_slot.copy.each_member, "value": EACH_MEMBER}));
        }
        if own_assistant {
            // A space whose host is gone from the list names itself.
            if let Some(space) = spaces.space.as_ref().filter(|_| spaces.value.is_none()) {
                let id = space.device_id.clone().unwrap_or_default();
                let label = space.label.clone().filter(|label| !label.is_empty()).unwrap_or_else(|| id.clone());
                device_options.insert(0, json!({"label": label, "value": id, "icon": crate::icons::device_icon_name(space.icon.as_deref(), space.is_server())}));
            }
            // #EXP-2161: each team's devices under its name (genUI option
            // `section`: the popup's heading, web's picker group heading).
            for pick in &spaces.picks {
                let mut option = json!({"label": pick.label, "value": pick.value, "icon": crate::icons::device_icon_name(pick.icon.as_deref(), pick.server), "section": pick.section});
                if !pick.online {
                    option["description"] = json!(domain::agent_settings::RUNS_ON_OFFLINE);
                }
                if pick.disabled {
                    option["disabled"] = json!(true);
                }
                device_options.push(option);
            }
        }
        let device_value = match bound_device {
            Some(_) if on_space => spaces.value.clone().or_else(|| spaces.space.as_ref().and_then(|space| space.device_id.clone())).unwrap_or_default(),
            Some(id) => id.to_string(),
            None if slot => EACH_MEMBER.to_string(),
            None => String::new(),
        };
        let space_waiting = spaces.space.as_ref().is_some_and(|space| self.space_waiting.as_deref() == Some(space.id.as_str()));
        let has_device = !slot || bound_device.is_some();
        // The Account row: THE account picker over the bound machine's
        // logins (brand mark + email), "Last used" when it reports none.
        let account_options_list = self.bound_device(agent, &devices, cx).as_ref().map(account_options).unwrap_or_default();
        let current = current_account(&account_options_list, agent.account.as_deref(), agent.cli.as_deref()).cloned();
        let logins: Vec<Value> = account_options_list
            .iter()
            .filter(|option| !option.id.is_empty())
            .map(|option| {
                let mut row = json!({"label": option.email, "value": option.account_option_key(), "icon": agent_mark_icon(option.agent)});
                if let Some(badge) = option.health.badge_label() {
                    row["description"] = json!(badge);
                }
                row
            })
            .collect();
        // #EXP-1660 / #EXP-1793: the agent's skills and MCP servers over its
        // team's lists. #EXP-1988: the Assistant's page draws them per team
        // instead (`teamPicks`), never in Runs on.
        let (rows, _) = queries::team_skills(cx, team_id);
        let mcp_entries = self.team_mcp(team_id);
        let mcp_shown = !assistant && (!mcp_entries.is_empty() || !agent.mcp_server_ids.is_empty());
        let mut picks = picks_projection(agent, &rows, mcp_entries, owner, mcp_shown);
        picks["skills"]["pick"] = json!(owner && !assistant);
        picks["skills"]["read"] = json!(!owner && !assistant);
        let team_picks: serde_json::Map<String, Value> = if assistant {
            self.doc_teams.iter().enumerate().map(|(ix, (team, _))| (team_key(ix), self.project_team(agent, team, cx))).collect()
        } else {
            Default::default()
        };
        // #EXP-1846: every agent's Model row (unpinned = the device default
        // for the login's CLI).
        let cli = agent.cli.clone().unwrap_or_else(|| "claude".to_string());
        let models: &[(&str, &str)] = if cli == "codex" { &crate::coding_selects::CODEX_MODEL_CHOICES } else { &crate::coding_selects::MODEL_CHOICES };
        // #FEED-365 (agent-settings.json `repository`): `None` first, then
        // the team's repositories by full name (case-insensitive); the value
        // reads `agentRepositoryValue` (an unknown or unset id = `None` muted,
        // the placeholder).
        let repository = if !assistant && !slot {
            repository_projection(team_id, self.repository_id.as_deref(), cx)
        } else {
            json!({"value": "", "options": []})
        };
        let instructions_text = match &self.load {
            InstructionsLoad::Ready(text) => self.instructions_draft.clone().unwrap_or_else(|| text.clone()),
            _ => String::new(),
        };
        // #EXP-1847: the agent's own voice, resolved against the member's.
        let voice = self.resolved_voice(agent, cx);
        let voice_copy = &domain::agent_settings::AGENT_VOICE.copy;
        let transcript = self.transcript_draft.clone().unwrap_or_else(|| voice.transcript.clone());
        let wake_phrase = self.wake_draft.clone().unwrap_or_else(|| voice.wake_phrase.clone());
        let read_text = |text: &str, placeholder: String| if text.is_empty() { json!({"shown": placeholder, "empty": true}) } else { json!({"shown": text, "empty": false}) };
        let agent_name = agent.name.clone().unwrap_or_default();
        // #EXP-1859: the team agent's Wake word (the Assistant's page keeps
        // its member row); off and disabled while the member has no voice
        // device or voice agent, as the Assistant's row.
        let (wake_row, wake_detail) = if assistant { (domain::agent_settings::WakeRow { on: false, error: None }, None) } else { self.wake_word_row(agent, cx) };
        let member = self.member_settings(cx);
        let wake_ready = member.voice_device_id.is_some() && member.agent_id.is_some();
        let wake_error = self.wake_word_error.clone().or(wake_row.error);
        json!({
            "assistant": assistant,
            "agentPage": !assistant,
            "owner": owner,
            "member": !owner,
            "icon": agent.icon.clone().unwrap_or_else(|| defaults.icon.clone()),
            "color": agent.color.clone().unwrap_or_else(|| defaults.color.clone()),
            "fields": {"name": self.name_draft.clone().unwrap_or_else(|| agent.name.clone().unwrap_or_default()), "instructions": instructions_text, "voiceTranscript": transcript, "voiceWakePhrase": wake_phrase},
            "voiceLanguage": {"value": voice.language, "options": etalk::voice::VOICE.languages.iter().map(|language| json!({"label": etalk::voice::language_label(&language.value, None), "value": language.value})).collect::<Vec<_>>()},
            "voice": {
                "clip": {"label": voice.clip_label, "pick": owner && !self.clip_busy, "read": !owner || self.clip_busy, "removable": owner && !self.clip_busy && agent.voice.clip_id.is_some()},
                "voiceTranscript": read_text(&transcript, voice_copy.transcript_placeholder.clone()),
                "voiceWakePhrase": read_text(&wake_phrase, domain::agent_settings::agent_wake_phrase_placeholder(&agent_name)),
                "wakeInvalid": self.wake_invalid.clone().unwrap_or_default(),
                "hasWakeInvalid": self.wake_invalid.is_some(),
                "wakeWord": {"checked": wake_row.on && wake_ready, "disabled": !wake_ready, "detail": wake_detail, "hint": wake_detail.is_some(),
                    "error": wake_error.clone().unwrap_or_default(), "hasError": !assistant && wake_error.is_some()},
            },
            "device": {"value": device_value, "options": device_options},
            "hasDevice": has_device,
            "spaceWaiting": space_waiting,
            "account": {"has": has_device && current.is_some(), "none": has_device && current.is_none(), "value": current.as_ref().map(|option| option.account_option_key()).unwrap_or_default(), "options": logins},
            "skills": picks["skills"],
            "mcpServers": picks["mcpServers"],
            "teamPicks": team_picks,
            "repository": repository,
            "repositoryShown": !assistant && !slot,
            "model": {"value": domain::agent_settings::assistant_model_value(agent.model.as_deref(), Some(&cli)), "options": models.iter().map(|(label, value)| json!({"label": label, "value": value})).collect::<Vec<_>>()},
            "triggerList": agent_triggers::project(&self.triggers, &agent.id, owner, cx),
            "instructionsLoading": matches!(self.load, InstructionsLoad::Loading),
            "instructionsFailed": matches!(self.load, InstructionsLoad::Failed),
            "instructionsReady": matches!(self.load, InstructionsLoad::Ready(_)),
            "error": self.error.as_ref().map(|message| message.to_string()).unwrap_or_default(),
            // The Assistant's message follows its Voice block (`render`).
            "hasError": self.error.is_some() && !assistant,
            "canDelete": owner && !assistant,
        })
    }
}

impl Render for AgentDetailPane {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "AgentDetailPane").entered();
        #[cfg(test)]
        if self.shot_settle > 0 {
            self.shot_settle -= 1;
            if let Some(view) = self.view.clone() {
                view.update(cx, |view, cx| view.advance_clock(std::time::Duration::from_millis(500), cx));
            }
            cx.notify();
        }
        // The nav clamps a stale Agent(id) selection away before this pane
        // shows, so a missing row is only a transient frame.
        let Some(agent) = self.sync(cx) else {
            return div().into_any_element();
        };
        let page = div().w_full().min_w_0().children(self.view.clone());
        if self.slot.is_some() {
            return gpui::InteractiveElement::id(page, SharedString::from(APPS.agent_slot.test_id.clone())).into_any_element();
        }
        if !agent.is_assistant() {
            return page.into_any_element();
        }
        // S-3: the Assistant's member voice block (its own document: push to
        // talk, wake word, meetings) right under the page's Voice group; the
        // form's error after it.
        let voice = self.voice.get_or_insert_with(|| cx.new(|cx| super::voice_prefs::VoicePrefsPane::assistant(window, cx))).clone();
        // The page's own gap (`gap_4`) above the member block.
        let gap = gpui::px(Ink::of(cx).r(1.));
        let mut column = v_flex().w_full().min_w_0().child(page).child(div().w_full().min_w_0().pt(gap).child(voice));
        if let Some(message) = self.error.clone() {
            column = column.child(div().pt_4().child(crate::action_error::field_error(message, cx).px_1()));
        }
        column.into_any_element()
    }
}

/// The document's surface id.
pub(crate) const SURFACE_ID: &str = "settings-agent";

impl AgentDetailPane {
    /// The page's state brought up to date: its agent's fields seeded, its
    /// reads asked, the document rebuilt when it must be, the projection
    /// written (the window's render; headless, #EDE-359, each change of the
    /// pane). The agent shown (`None`: none, a transient frame).
    pub(crate) fn sync(&mut self, cx: &mut gpui::Context<Self>) -> Option<AgentDefRow> {
        let agent = self.selected_agent_id(cx).and_then(|id| crate::session_data::agent_def(&id, cx))?;
        // #EXP-1849: the slot shows no name or instructions to seed.
        if self.slot.is_none() {
            self.sync_selected_agent(&agent, cx);
        }
        let team_id = agent.team_id.clone().or_else(|| settings_team_id(&self.nav, cx)).unwrap_or_default();
        // #EXP-1988 (`teamPicks`): Settings › Assistant draws one section per
        // synced team by name (case-insensitive, then id), as the team
        // switcher lists them (a personal team never syncs).
        let teams: Vec<(String, String)> = if agent.is_assistant() && self.slot.is_none() {
            let mut teams: Vec<(String, String)> = Store::global(cx).collections().teams_sorted(cx).into_iter().map(|team| (team.id, team.name)).collect();
            teams.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then_with(|| a.0.cmp(&b.0)));
            teams
        } else {
            Vec::new()
        };
        if teams.is_empty() {
            self.ensure_mcp_loaded(&team_id, cx);
        }
        for (team, _) in &teams {
            self.ensure_mcp_loaded(team, cx);
        }
        self.ensure_member_voice(cx);
        // #EXP-1847: the wake phrase's placeholder names the agent (a
        // static prop): a renamed agent rebuilds the tree.
        let placeholder = domain::agent_settings::agent_wake_phrase_placeholder(agent.name.as_deref().unwrap_or_default());
        let light = theme::is_light();
        if light != self.light || (self.slot.is_none() && (placeholder != self.wake_placeholder || teams != self.doc_teams)) {
            self.light = light;
            let root = if self.slot.is_some() { slot_document(&Ink::of(cx)) } else { document(&Ink::of(cx), &Chrome::of(cx), &placeholder, &teams) };
            let tree: eui_core::NestedNode = serde_json::from_value(root.clone()).expect("the agent document parses");
            if let Some(view) = self.view.clone() {
                view.update(cx, |view, cx| {
                    view.set_nested(tree, cx);
                });
            }
            self.root = root;
            self.wake_placeholder = placeholder;
            self.doc_teams = teams;
        }
        // #EXP-2161: while the Assistant's member space waits for approval.
        let space_id = (agent.is_assistant() && self.slot.is_none())
            .then(|| space_rows(agent.device_id.as_deref().filter(|id| !id.is_empty()), cx).space.map(|space| space.id))
            .flatten();
        self.ensure_space_poll(space_id, cx);
        let projection = self.project(&agent, &team_id, cx);
        self.binding.update(cx, |binding, cx| binding.update_state(|state| *state = projection, cx));
        Some(agent)
    }
}

/// #EXP-1859: the agents of the member's teams as synced (the agents shape
/// is member-only), the wake rules' `agents`.
fn synced_agents(cx: &App) -> Vec<AgentDefRow> {
    Store::try_global(cx).map(|store| store.collections().agents.read(cx).iter().cloned().collect()).unwrap_or_default()
}

/// #EXP-1859: the member's voice settings as the wake rules read them.
fn wake_input(settings: &etalk::voice::VoiceSettings) -> domain::agent_settings::WakeSettings<'_> {
    domain::agent_settings::WakeSettings {
        voice_device_id: settings.voice_device_id.as_deref(),
        agent_id: settings.agent_id.as_deref(),
        wake_word: settings.wake_word,
        wake_agent_ids: &settings.wake_agent_ids,
        member: domain::agent_settings::MemberVoice {
            language: settings.language(),
            voice_file: &settings.voice_file,
            voice_transcript: &settings.voice_transcript,
            wake_phrase: &settings.wake_phrase,
        },
    }
}

/// The pane's plugin: the IDE's, and the name / instructions edits for
/// the pane.
struct PanePlugin {
    pane: gpui::WeakEntity<AgentDetailPane>,
    inner: crate::exponential_ui_host::IdePlugin,
}

impl HostPlugin for PanePlugin {
    fn icon(&self, name: &str) -> Option<SharedString> {
        // #EXP-1793: an MCP server's catalog brand mark (THE picker's glyph).
        if let Some(slug) = name.strip_prefix(MCP_BRAND_PREFIX) {
            use gpui_component::IconNamed as _;
            return crate::icons::registry::brand::by_slug(slug).map(|icon| icon.path());
        }
        self.inner.icon(name)
    }

    fn icon_element(&self, name: &str, size: f32, color: gpui::Hsla, cx: &App) -> Option<gpui::AnyElement> {
        // The Assistant's mark is the IDE's own logo (the rail's
        // `ExpIcon::Logo`, full bleed) filling its 36 px box
        // (web `AssistantMark size-9`), past the theme's icon rung.
        if name == "brand-exponential" {
            return Some(gpui_component::Icon::from(crate::icons::ExpIcon::Logo).size(gpui::px(36.)).text_color(color).into_any_element());
        }
        self.inner.icon_element(name, size, color, cx)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn on_input(&self, event: &eui_gpui::host::InputEvent, cx: &mut App) {
        let commit = event.kind == eui_gpui::host::InputKind::Commit;
        let field = event.name.clone();
        let value = event.value.as_str().unwrap_or_default().to_string();
        let pane = self.pane.clone();
        cx.defer(move |cx| {
            let _ = pane.update(cx, |pane, cx| pane.edited(&field, value, commit, cx));
        });
    }
}

/// The Skills row (owners pick, members read).
/// #EXP-1849: the slot picker's `Each member's own device` value (writes
/// `deviceId: ""`).
const EACH_MEMBER: &str = "__each-member__";

/// #EXP-1988: a Settings › Assistant team section's pick actions (the
/// event's context names the team).
const TEAM_SKILLS: &str = "teamSkills";
const TEAM_MCP_SERVERS: &str = "teamMcpServers";

/// The `/pane/teamPicks` key of the `ix`th team section.
fn team_key(ix: usize) -> String {
    format!("t{ix}")
}

/// THE skills and MCP servers rows' state over one team's lists
/// (`skills.json` `agentRow`, `mcpRow`): the picked rows in list order (an
/// id whose row is gone is not shown), the summary, the options.
fn picks_projection(agent: &AgentDefRow, rows: &[domain::rows::SkillRow], mcp_entries: &[api::mcp_servers::McpServerListEntry], owner: bool, mcp_shown: bool) -> Value {
    let picked: Vec<&domain::rows::SkillRow> = rows.iter().filter(|skill| agent.skill_ids.iter().any(|id| id == &skill.id)).collect();
    let names: Vec<&str> = picked.iter().map(|skill| skill.name.as_str()).collect();
    let mcp_picked: Vec<&api::mcp_servers::McpServerListEntry> = mcp_entries.iter().filter(|entry| agent.mcp_server_ids.contains(&entry.config.id)).collect();
    let mcp_names: Vec<&str> = mcp_picked.iter().map(|entry| entry.config.name.as_str()).collect();
    json!({
        "skills": {"value": picked.iter().map(|skill| skill.id.as_str()).collect::<Vec<_>>().join(","), "summary": domain::skills::agent_skills_value(&names), "empty": names.is_empty(), "some": !names.is_empty(),
            "options": rows.iter().map(|skill| {
                // THE skills picker's row: the docs glyph, the name, the description caption.
                let mut option = json!({"label": skill.name, "value": skill.id, "icon": "ui-docs"});
                if !skill.description.is_empty() {
                    option["description"] = json!(skill.description);
                }
                option
            }).collect::<Vec<_>>()},
        "mcpServers": {"value": mcp_picked.iter().map(|entry| entry.config.id.as_str()).collect::<Vec<_>>().join(","), "summary": domain::agent_settings::agent_mcp_servers_value(&mcp_names), "empty": mcp_names.is_empty(),
            "pick": owner && mcp_shown, "read": !owner && mcp_shown,
            "options": mcp_entries.iter().map(mcp_option).collect::<Vec<_>>()},
    })
}

/// A row's change event carrying `context` (a team section's `teamId`).
fn with_context(mut row: Value, context: &Option<Value>) -> Value {
    if let Some(context) = context {
        row["on"]["change"]["event"]["context"] = context.clone();
    }
    row
}

/// THE skills row (skills.json `agentRow`: owners pick, members read) over
/// `/pane/<base>`; `id` prefixes the row ids.
fn skills_rows(ink: &Ink, id: &str, base: &str, action: &str, context: &Option<Value>) -> [Value; 2] {
    let label = domain::skills::AGENT_ROW_LABEL;
    let mut pick = with_context(select_row(id, label, base, action, json!({"multiple": true, "searchable": true, "placeholder": domain::skills::agent_skills_value(&[])})), context);
    pick["visible"] = path(&format!("/pane/{base}/pick"));
    [pick, value_row(ink, &format!("{id}_read"), path(&format!("/pane/{base}/read")), label, path(&format!("/pane/{base}/summary")), path(&format!("/pane/{base}/empty")))]
}

/// #EXP-1793: an MCP server's catalog brand as a document icon name (the
/// plugin resolves it).
const MCP_BRAND_PREFIX: &str = "mcp-brand:";

/// #EXP-1793: one MCP servers option as THE composer's picker draws it (the
/// server's mark, its name, the host or command; a server the viewer has
/// not connected says so, `launch_options::mcp_block_reason`).
fn mcp_option(entry: &api::mcp_servers::McpServerListEntry) -> Value {
    let config = &entry.config;
    let url = config.url.as_deref().filter(|url| !url.trim().is_empty());
    let icon = match crate::picker::mcp_server_picker::mcp_catalog_entry_for(url).filter(|catalog| crate::icons::registry::brand::by_slug(catalog.mark).is_some()) {
        Some(catalog) => format!("{MCP_BRAND_PREFIX}{}", catalog.mark),
        None if url.is_none() && config.command.as_deref().is_some_and(|command| !command.trim().is_empty()) => "session-shell".to_string(),
        None => "ui-mcp".to_string(),
    };
    let description = crate::launch_options::mcp_block_reason(&entry.connection)
        .or_else(|| crate::picker::mcp_server_picker::mcp_host(url))
        .or_else(|| config.command.clone().filter(|command| !command.is_empty()));
    let mut option = json!({"label": config.name, "value": config.id, "icon": icon});
    if let Some(description) = description {
        option["description"] = json!(description);
    }
    option
}

/// #EXP-1793 (agent-settings.json `mcpRow`): the MCP servers row (owners
/// pick, members read), shown while the team has a server or the agent
/// names one.
fn mcp_rows(ink: &Ink, id: &str, base: &str, action: &str, context: &Option<Value>) -> [Value; 2] {
    let label = domain::agent_settings::MCP_ROW_LABEL;
    let mut pick = with_context(select_row(id, label, base, action, json!({"multiple": true, "searchable": true, "placeholder": domain::agent_settings::agent_mcp_servers_value(&[])})), context);
    pick["visible"] = path(&format!("/pane/{base}/pick"));
    [pick, value_row(ink, &format!("{id}_read"), path(&format!("/pane/{base}/read")), label, path(&format!("/pane/{base}/summary")), path(&format!("/pane/{base}/empty")))]
}

/// #EXP-1988 (agent-settings.json `page.sections` `team-picks`): one
/// section per team on Settings › Assistant: THE section header (the
/// team's name) over THE grouped card holding THE skills and MCP servers
/// rows over that team's lists.
fn team_pick_sections(ink: &Ink, teams: &[(String, String)]) -> Vec<Value> {
    teams
        .iter()
        .enumerate()
        .map(|(ix, (team_id, name))| {
            let key = team_key(ix);
            let context = Some(json!({"teamId": team_id}));
            let [skills_pick, skills_read] = skills_rows(ink, &format!("team_{key}_skills"), &format!("teamPicks/{key}/skills"), TEAM_SKILLS, &context);
            let [mcp_pick, mcp_read] = mcp_rows(ink, &format!("team_{key}_mcp_servers"), &format!("teamPicks/{key}/mcpServers"), TEAM_MCP_SERVERS, &context);
            let mut rows = vec![skills_pick, skills_read];
            rows.extend(divided(ink, mcp_pick));
            rows.extend(divided(ink, mcp_read));
            let mut section = banded(ink, &format!("team_picks_{key}"), name, ink.group(&format!("team_picks_{key}_group"), rows));
            section["visible"] = path("/pane/assistant");
            section
        })
        .collect()
}

/// The Instructions card: the chrome-less field in a glass group, its label
/// as the caption UNDER it; the read's skeleton, or its Retry when it failed.
fn instructions(ink: &Ink, chrome: &Chrome) -> Value {
    let field = instructions_field(path("/pane/instructionsReady"));
    // `feedback::skeleton_text`: three bars (280, 220, 160) `gap_3`, `p_4`.
    let bars: Vec<Value> = [280., 220., 160.].iter().enumerate().map(|(ix, w): (usize, &f32)| json!({"id": format!("instructions_bar_{ix}"), "component": "Skeleton", "props": {"width": w.to_string(), "height": "8"}, "style": {"width": w, "height": 8, "flexShrink": 0, "borderRadius": 4, "backgroundColor": chrome.skeleton}})).collect();
    let loading = json!({"id": "instructions_loading", "component": "Box", "visible": path("/pane/instructionsLoading"), "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(0.75), "width": "100%", "padding": ink.r(1.)}, "children": bars});
    let failed = failed_state(ink, "instructions_failed", "settings-agents", "Couldn't load the instructions", path("/pane/instructionsFailed"));
    let caption = instructions_caption(ink);
    json!({"id": "instructions_card", "component": "Box", "visible": path("/pane/agentPage"), "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(0.25), "width": "100%"},
        "children": [ink.group("instructions_group", vec![loading, failed, field]), caption]})
}

/// The Assistant's identity: the brand mark, 36 px (never a
/// stored icon, web `AssistantMark size-9`) + the name.
fn assistant_identity(ink: &Ink) -> Value {
    let mark = json!({"id": "assistant_mark", "component": "Box", "style": {"display": "flex", "alignItems": "center", "justifyContent": "center", "width": 36, "height": 36, "flexShrink": 0, "borderRadius": 9999},
        "children": [{"id": "assistant_mark_icon", "component": "Icon", "props": {"name": "brand-exponential"}, "style": {"width": 36, "height": 36, "color": ink.foreground}}]});
    let name = json!({"id": "assistant_name", "component": "Input", "props": {"variant": "bare", "label": "Name", "name": "name", "placeholder": AGENT_SETTINGS.copy.name_placeholder.clone(), "value": path("/pane/fields/name")}, "style": {"flexGrow": 1, "minWidth": 0}});
    let mut row = ink.shell("assistant_identity", false, json!(true), vec![mark, name]);
    row["style"]["gap"] = json!(ink.r(0.5));
    row
}

/// A band over its group (EXP-1557: each Assistant group heads with THE band).
fn banded(ink: &Ink, id: &str, label: &str, group: Value) -> Value {
    json!({"id": id, "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [ink.band(&format!("{id}_band"), label, None), group]})
}

/// The Runs on rows: device, account, model, repository (team agents),
/// skills, MCP servers (members read; account and model only while
/// `/pane/hasDevice`).
fn runs_on_rows(ink: &Ink) -> Vec<Value> {
    let read_only = |mut row: Value| {
        row["props"]["disabled"] = path("/pane/member");
        row
    };
    // #EXP-1988: the Assistant's page draws these per team (`/pane/skills/pick`
    // and `/pane/mcpServers/pick` are false there).
    let [skills_pick, skills_read] = skills_rows(ink, "skills", "skills", "skills", &None);
    let [mcp_pick, mcp_read] = mcp_rows(ink, "mcp_servers", "mcpServers", "mcpServers", &None);
    let [account_pick, account_none] = account_rows(ink);
    let mut model = read_only(select_row("model", crate::chat_screen::MENU_MODEL, "model", "model", json!({})));
    model["visible"] = path("/pane/hasDevice");
    // #FEED-365 (agent-settings.json `repository`): right after Model, team
    // agents only; THE board form's repository row (`row` Select).
    let mut repository = read_only(repository_row());
    repository["visible"] = path("/pane/repositoryShown");
    // #EXP-2161: the Assistant's Device row reads `copy.noDevice` while it
    // has none (its space ended), then `copy.waiting` muted under it while
    // its member space waits for approval.
    let mut device = read_only(device_row());
    device["visible"] = path("/pane/agentPage");
    let space_copy = &domain::member_space::MEMBER_SPACE.copy;
    let mut assistant_device = read_only(select_row("assistant_device", field_label("device"), "device", "device", json!({"placeholder": space_copy.no_device.clone(), "popupMinWidth": 170})));
    assistant_device["visible"] = path("/pane/assistant");
    let waiting = ink.shell("space_waiting", false, path("/pane/spaceWaiting"), vec![ink.text("space_waiting_text", json!(space_copy.waiting.clone()), SM, &ink.muted)]);
    let mut runs_on = vec![device, assistant_device];
    runs_on.extend(divided(ink, waiting));
    runs_on.extend(divided(ink, read_only(account_pick)));
    runs_on.extend(divided(ink, account_none));
    runs_on.extend(divided(ink, model));
    runs_on.extend(divided(ink, repository));
    runs_on.extend(divided(ink, skills_pick));
    runs_on.extend(divided(ink, skills_read));
    runs_on.extend(divided(ink, mcp_pick));
    runs_on.extend(divided(ink, mcp_read));
    runs_on
}

/// #EXP-1849 (apps.json `agentSlot`): the App settings' Agent group: the
/// section header `copy.title` over THE Runs on rows.
fn slot_document(ink: &Ink) -> Value {
    json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "minWidth": 0, "maxWidth": APPS.editor_tabs.settings_max_width},
        "children": [banded(ink, "agent_slot", &APPS.agent_slot.copy.title, ink.group("agent_slot_group", runs_on_rows(ink)))]})
}

/// The pane's tree (`gap_4`, #EXP-1846 `page`): identity; Runs on; the
/// Triggers list; Voice (#EXP-1847: every agent's rows; the Assistant's
/// member block follows the document); Instructions, the error and the
/// owner's Delete (team agents).
fn document(ink: &Ink, chrome: &Chrome, wake_placeholder: &str, teams: &[(String, String)]) -> Value {
    let copy = &AGENT_SETTINGS.copy;
    // Identity: the team agent's icon + colour + name, or the Assistant's mark + name.
    let mut agent_identity = identity(ink);
    agent_identity["visible"] = path("/pane/agentPage");
    let mut mark_identity = assistant_identity(ink);
    mark_identity["visible"] = path("/pane/assistant");
    let identity_group = ink.group("identity_group", vec![agent_identity, mark_identity]);
    // Runs on: device, account, model, skills, MCP servers (members read).
    let runs_on = runs_on_rows(ink);
    let voice_copy = &domain::agent_settings::AGENT_VOICE.copy;
    let wake_invalid = field_error(ink, chrome, "voice_wake_invalid", path("/pane/voice/wakeInvalid"), path("/pane/voice/hasWakeInvalid"));
    // #EXP-1859: why a team agent that is on does not listen, inline.
    let wake_word_error = field_error(ink, chrome, "voice_wake_word_error", path("/pane/voice/wakeWord/error"), path("/pane/voice/wakeWord/hasError"));
    let voice = json!({"id": "voice", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"},
        "children": [ink.band("voice_band", voice_copy.label.as_str(), None), ink.group("voice_group", voice_rows(ink, chrome, wake_placeholder)), wake_invalid, wake_word_error]});
    let error = field_error(ink, chrome, "error", path("/pane/error"), path("/pane/hasError"));
    let size = ink.r(SM);
    let delete = json!({"id": "delete", "component": "Box", "visible": path("/pane/canDelete"), "props": {"pressable": true}, "@accessibility": {"label": field_label("delete")}, "on": {"press": {"event": {"name": "delete"}}},
        "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "justifyContent": "center", "alignSelf": "flex-start", "flexShrink": 0, "gap": ink.r(0.25), "height": 32, "paddingHorizontal": 12, "borderRadius": chrome.radius, "backgroundColor": chrome.danger_bg, "cursor": "pointer", ":hover": {"backgroundColor": chrome.danger_hover}},
        "children": [
            {"id": "delete_icon", "component": "Icon", "props": {"name": "ui-delete"}, "style": {"width": ink.r(SM), "height": ink.r(SM), "color": chrome.danger_fg, "flexShrink": 0}},
            {"id": "delete_text", "component": "Text", "props": {"text": field_label("delete")}, "style": {"fontSize": size, "lineHeight": size, "color": chrome.danger_fg, "flexShrink": 0}},
        ]});
    let mut children = vec![identity_group, banded(ink, "runs_on", &copy.runs_on, ink.group("runs_on_group", runs_on))];
    // #EXP-1988: the Assistant's per-team picks right after Runs on.
    children.extend(team_pick_sections(ink, teams));
    children.extend([agent_triggers::section(ink, chrome), voice, instructions(ink, chrome), error, delete]);
    json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(1.), "width": "100%", "minWidth": 0}, "children": children})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-1629: the document raises no issue a debug build's mount check
    /// refuses (#EXP-1767's class).
    #[test]
    fn the_document_raises_no_unexpected_issue() {
        let tree = document(&super::super::readiness::tests::test_ink(), &Chrome::test(), "Hey Sloppy", &[]);
        let bound = super::super::doc::bound_values(&tree);
        let mut surface = eui_core::surface::Surface::new("settings-agent", Default::default());
        let outcome = surface.set_nested(serde_json::from_value(tree).expect("parses"));
        let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
        assert!(issues.is_empty(), "{issues:?}");
    }

    /// #EXP-1988 (`page.sections` `team-picks`): the Assistant's page draws one
    /// section per team right after Runs on, headed by the team's name, over
    /// THE skills and MCP servers rows bound to that team; it raises no issue.
    #[test]
    fn the_team_pick_sections_follow_runs_on() {
        let teams = vec![("t-a".to_string(), "Alpha".to_string()), ("t-b".to_string(), "Beta".to_string())];
        let tree = document(&super::super::readiness::tests::test_ink(), &Chrome::test(), "Hey Sloppy", &teams);
        let bound = super::super::doc::bound_values(&tree);
        let mut surface = eui_core::surface::Surface::new("settings-agent", Default::default());
        let outcome = surface.set_nested(serde_json::from_value(tree.clone()).expect("parses"));
        let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
        assert!(issues.is_empty(), "{issues:?}");
        let top: Vec<&str> = tree["children"].as_array().unwrap().iter().filter_map(|node| node["id"].as_str()).collect();
        let runs_on = top.iter().position(|id| *id == "runs_on").unwrap();
        assert_eq!(&top[runs_on + 1..runs_on + 3], ["team_picks_t0", "team_picks_t1"]);
        let mut found = Vec::new();
        ids(&tree, &mut found);
        for id in ["team_t0_skills", "team_t0_skills_read", "team_t0_mcp_servers", "team_t0_mcp_servers_read", "team_t1_skills", "team_t1_mcp_servers"] {
            assert!(found.iter().any(|found| found == id), "{id}");
        }
        let text = tree.to_string();
        assert!(text.contains("\"Alpha\"") && text.contains("\"Beta\""));
        assert!(text.contains(r#"{"context":{"teamId":"t-b"},"name":"teamMcpServers"}"#) || text.contains(r#"{"name":"teamMcpServers","context":{"teamId":"t-b"}}"#), "{text}");
    }

    /// Every id in a document tree.
    fn ids(node: &Value, out: &mut Vec<String>) {
        if let Some(id) = node.get("id").and_then(Value::as_str) {
            out.push(id.to_string());
        }
        for child in node.get("children").and_then(Value::as_array).into_iter().flatten() {
            ids(child, out);
        }
    }

    /// #EXP-1847: every agent's page carries the Voice band with its four
    /// rows in the fixture's order (no longer Assistant-only), the wake
    /// phrase's placeholder naming the agent.
    #[test]
    fn every_agent_page_has_the_voice_rows() {
        let tree = document(&super::super::readiness::tests::test_ink(), &Chrome::test(), "Hey Sloppy", &[]);
        let mut found = Vec::new();
        ids(&tree, &mut found);
        let voice = tree["children"].as_array().unwrap().iter().find(|node| node["id"] == "voice").expect("the voice section");
        assert!(voice.get("visible").is_none(), "shown for every agent");
        let order: Vec<usize> = ["voice_band", "voice_language", "voice_clip", "voice_transcript", "voice_wake_phrase", "voice_wake_word", "voice_wake_word_error"]
            .iter()
            .map(|id| found.iter().position(|found| found == id).unwrap_or_else(|| panic!("{id}")))
            .collect();
        assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
        assert!(found.iter().any(|id| id == "voice_clip_remove"));
        let wake = serde_json::to_string(&tree).unwrap();
        assert!(wake.contains("\"placeholder\":\"Hey Sloppy\""));
        assert!(wake.contains(&domain::agent_settings::AGENT_VOICE.copy.transcript_placeholder));
        // #EXP-1859: the Wake word switch shows on a team agent's page only.
        let wake_word = voice["children"][1]["children"].as_array().unwrap().iter().find(|node| node["id"] == "voice_wake_word").expect("the wake word row");
        assert!(wake_word["visible"].to_string().contains("/pane/agentPage"), "{}", wake_word["visible"]);
        assert!(wake.contains(&format!("\"{}\"", domain::agent_settings::AGENT_VOICE.wake.copy.wake_word)));
    }

    /// #FEED-365 (`page.sections` runs-on): the Repository row sits right
    /// after Model, labelled and placeholdered from the fixture, shown only
    /// on a team agent's page.
    #[test]
    fn the_repository_row_follows_model() {
        let tree = document(&super::super::readiness::tests::test_ink(), &Chrome::test(), "Hey Sloppy", &[]);
        let mut found = Vec::new();
        ids(&tree, &mut found);
        let at = |id: &str| found.iter().position(|found| found == id).unwrap_or_else(|| panic!("{id}"));
        assert!(at("model") < at("repository_divider") && at("repository_divider") < at("repository") && at("repository") < at("skills"));
        let text = tree.to_string();
        assert!(text.contains(r#""label":"Repository""#), "{text}");
        assert!(text.contains(r#""placeholder":"None""#), "{text}");
        assert!(text.contains("/pane/repositoryShown"));
    }

    /// #EXP-1849: the App settings' Agent group raises none either, and
    /// heads with the fixture's title.
    #[test]
    fn the_slot_document_raises_no_unexpected_issue() {
        let tree = slot_document(&super::super::readiness::tests::test_ink());
        let bound = super::super::doc::bound_values(&tree);
        let mut surface = eui_core::surface::Surface::new("settings-app-agent", Default::default());
        let outcome = surface.set_nested(serde_json::from_value(tree.clone()).expect("parses"));
        let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
        assert!(issues.is_empty(), "{issues:?}");
        assert!(tree.to_string().contains(&format!("\"{}\"", APPS.agent_slot.copy.title)));
        assert_eq!(APPS.agent_slot.copy.title, "Agent");
        assert_eq!(APPS.agent_slot.copy.each_member, "Each member's own device");
    }

    fn option(agent: &str, id: &str, is_last_used: bool) -> coding::AccountOption {
        coding::AccountOption {
            id: id.to_string(),
            agent: coding::CodingAgent::parse(agent).expect("contract agent"),
            email: format!("{id}@example.com"),
            is_last_used,
            health: coding::Health::Ok,
            limits: None,
        }
    }

    /// The labels come from the fixture's fields, in its words.
    #[test]
    fn field_labels_come_from_the_fixture() {
        assert_eq!(field_label("device"), "Device");
        assert_eq!(field_label("account"), "Account");
        assert_eq!(field_label("triggers"), "Triggers");
        assert_eq!(field_label("instructions"), "Instructions");
        assert_eq!(field_label("delete"), "Delete agent");
        assert_eq!(field_label("nope"), "");
    }

    /// The Account row reads THE rule: the stored profile (of the agent's
    /// CLI), else that CLI's first login, else the machine's last used one.
    #[test]
    fn the_account_row_reads_the_pin_then_the_last_used_login() {
        let options = vec![option("codex", "work", true), option("claude", "home", false), option("claude", "side", false)];
        let pick = |account: Option<&str>, cli: Option<&str>| current_account(&options, account, cli).map(|option| option.id.clone());
        assert_eq!(pick(Some("side"), None), Some("side".to_string()));
        assert_eq!(pick(Some("side"), Some("claude")), Some("side".to_string()));
        // A pin of another CLI = that CLI's first login.
        assert_eq!(pick(Some("side"), Some("codex")), Some("work".to_string()));
        assert_eq!(pick(Some("work"), Some("claude")), Some("home".to_string()));
        // A pin the machine no longer reports, or none.
        assert_eq!(pick(Some("gone"), None), Some("work".to_string()));
        assert_eq!(pick(None, None), Some("work".to_string()));
        // No last used login: the first row.
        let none_last = vec![option("claude", "home", false)];
        assert_eq!(current_account(&none_last, None, None).map(|option| option.id.as_str()), Some("home"));
        assert!(current_account(&[], None, None).is_none());
        // The agent-named unpinned rows are no login: the row reads Last used.
        let unpinned = vec![option("claude", "", true)];
        assert!(current_account(&unpinned, None, Some("claude")).is_none());
    }
}
