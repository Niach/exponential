//! #EXP-2696: THE New composer (issues and chats behind the one New button),
//! the Rust twin of `packages/domain-contract/src/new-composer.ts`, locked by
//! `fixtures/new-composer.json` (its `$comment` holds the rules): the top
//! row's tabs, the bottom row, the team filter, what closing does to the
//! draft, what counts as content and how the composer stands.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::agent_settings::ordered_agents;
use crate::rows::AgentDefRow;

const NEW_COMPOSER_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/new-composer.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NewComposerTestIds {
    pub root: String,
    pub tabs: String,
    #[serde(rename = "agentPlace")]
    pub agent_place: String,
    #[serde(rename = "devicePlace")]
    pub device_place: String,
    pub more: String,
    #[serde(rename = "teamFilter")]
    pub team_filter: String,
    pub expand: String,
    pub close: String,
    pub title: String,
    pub field: String,
    #[serde(rename = "bottomRow")]
    pub bottom_row: String,
    pub plus: String,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewComposerCopy {
    pub issue: String,
    pub agent: String,
    pub device: String,
    pub create_issue: String,
    pub create: String,
    pub all_teams: String,
    pub teams: String,
    /// `{count} teams`.
    pub teams_count: String,
    pub more: String,
    pub expand: String,
    pub collapse: String,
    pub close: String,
    pub discard: String,
    pub draft_saved: String,
    pub reopen: String,
    pub title_placeholder: String,
    pub description_placeholder: String,
    /// `Message {name}…`.
    pub agent_placeholder: String,
    /// `What should we build on {device}?`.
    pub device_placeholder: String,
    /// `{name} is not available.`.
    pub unavailable: String,
    pub agent_unavailable: String,
    pub device_unavailable: String,
    /// `{name} is offline.`.
    pub device_offline: String,
    /// `No agent is signed in on {name}.`.
    pub device_no_agent: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewComposerPresentationSpec {
    pub floating_width: f32,
    pub expanded_width: f32,
    pub top_offset: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewComposerMotion {
    pub switch_ms: u64,
    /// The sheet growing into the full-screen page and back (phones).
    pub present_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MaxVisible {
    pub wide: usize,
    pub phone: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewComposerTabsSpec {
    pub max_visible: MaxVisible,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NewComposerBottomRowSpec {
    pub issue: Vec<String>,
    pub agent: Vec<String>,
    pub device: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewComposerTeamFilterSpec {
    pub all_value: String,
}

/// `new-composer.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewComposerSpec {
    pub test_ids: NewComposerTestIds,
    pub copy: NewComposerCopy,
    pub presentation: NewComposerPresentationSpec,
    pub motion: NewComposerMotion,
    pub tabs: NewComposerTabsSpec,
    pub bottom_row: NewComposerBottomRowSpec,
    pub team_filter: NewComposerTeamFilterSpec,
}

pub static NEW_COMPOSER: LazyLock<NewComposerSpec> =
    LazyLock::new(|| serde_json::from_str(NEW_COMPOSER_JSON).expect("new-composer.json parses"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ComposerTabKind {
    Issue,
    Agent,
    Device,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ComposerFormFactor {
    Phone,
    Wide,
}

/// One tab of the top row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerTab {
    /// `issue`, `agent:<id>` or `device:<id>`.
    pub value: String,
    pub kind: ComposerTabKind,
    pub label: String,
    /// A divider stands before it (the first device the row shows).
    pub separator_before: bool,
}

impl ComposerTab {
    /// The agent or device id behind an `agent:` / `device:` tab.
    pub fn target_id(&self) -> Option<&str> {
        self.value.split_once(':').map(|(_, id)| id)
    }
}

/// A device as the tabs read it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ComposerTabsDevice {
    pub id: String,
    pub name: String,
    pub online: bool,
    /// Runs coding sessions (the desktop app or the CLI daemon).
    pub coding: bool,
}

/// TS `ComposerTargetState`: `Loading` = the target's list is not in yet,
/// `Missing` = it cannot be sent to now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ComposerTargetState {
    #[default]
    Ready,
    Loading,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComposerTabs {
    /// Every target, in order: Issue, the agents, the eligible devices.
    pub tabs: Vec<ComposerTab>,
    /// The selected tab's value (never empty).
    pub selected: String,
    /// The selected target: Send only while `Ready`.
    pub state: ComposerTargetState,
    /// `Missing`: the line under the box.
    pub notice: Option<String>,
}

impl ComposerTabs {
    pub fn selected_tab(&self) -> Option<&ComposerTab> {
        self.tabs.iter().find(|tab| tab.value == self.selected)
    }
}

pub const ISSUE_TAB: &str = "issue";

pub fn agent_tab(id: &str) -> String {
    format!("agent:{id}")
}

pub fn device_tab(id: &str) -> String {
    format!("device:{id}")
}

/// TS `composerTarget`: a tab value's kind and id; None = malformed.
pub fn composer_target(value: &str) -> Option<(ComposerTabKind, Option<&str>)> {
    if value == ISSUE_TAB {
        return Some((ComposerTabKind::Issue, None));
    }
    let (kind, id) = value.split_once(':').filter(|(_, id)| !id.is_empty())?;
    match kind {
        "agent" => Some((ComposerTabKind::Agent, Some(id))),
        "device" => Some((ComposerTabKind::Device, Some(id))),
        _ => None,
    }
}

/// What [`composer_tabs`] reads.
#[derive(Debug, Clone, Copy)]
pub struct ComposerTabsInput<'a> {
    pub me: Option<&'a str>,
    /// Every listed device; only the online coding ones are targets.
    pub devices: &'a [ComposerTabsDevice],
    /// The last pick, the opener's seed or the restored tab.
    pub picked: Option<&'a str>,
    /// The picked target's last known name.
    pub picked_name: Option<&'a str>,
    pub agents_loaded: bool,
    pub devices_loaded: bool,
}

/// TS `composerTabs`: the targets for a viewer. The pick stays selected even
/// when its target is gone; only nothing picked (None, malformed) = the
/// default (the Assistant, else the first agent, else Issue).
pub fn composer_tabs<'a>(agents: impl IntoIterator<Item = &'a AgentDefRow>, input: ComposerTabsInput<'_>) -> ComposerTabs {
    let copy = &NEW_COMPOSER.copy;
    let tab = |value: String, kind, label: String| ComposerTab { value, kind, label, separator_before: false };
    let mut agents: Vec<ComposerTab> = ordered_agents(agents, input.me)
        .into_iter()
        .map(|agent| tab(agent_tab(&agent.id), ComposerTabKind::Agent, agent.name.clone().unwrap_or_default()))
        .collect();
    let mut devices: Vec<ComposerTab> = input
        .devices
        .iter()
        .filter(|device| device.online && device.coding)
        .map(|device| tab(device_tab(&device.id), ComposerTabKind::Device, device.name.clone()))
        .collect();
    let picked = input.picked.and_then(|value| composer_target(value).map(|(kind, id)| (value, kind, id)));
    let mut state = ComposerTargetState::Ready;
    let mut notice = None;
    if let Some((value, kind, Some(id))) = picked {
        let is_agent = kind == ComposerTabKind::Agent;
        let own = if is_agent { &mut agents } else { &mut devices };
        if !own.iter().any(|tab| tab.value == value) {
            let listed = if is_agent { None } else { input.devices.iter().find(|device| device.id == id) };
            let name = listed.map(|device| device.name.as_str()).filter(|name| !name.is_empty()).or(input.picked_name.filter(|name| !name.is_empty()));
            let label = name.unwrap_or(if is_agent { &copy.agent } else { &copy.device });
            own.push(tab(value.to_string(), kind, label.to_string()));
            let loaded = if is_agent { input.agents_loaded } else { input.devices_loaded };
            if loaded {
                state = ComposerTargetState::Missing;
                let template = match (name, listed) {
                    (None, _) if is_agent => &copy.agent_unavailable,
                    (None, _) => &copy.device_unavailable,
                    (Some(_), None) => &copy.unavailable,
                    (Some(_), Some(device)) if device.online => &copy.device_no_agent,
                    (Some(_), Some(_)) => &copy.device_offline,
                };
                notice = Some(template.replace("{name}", name.unwrap_or_default()));
            } else {
                state = ComposerTargetState::Loading;
            }
        }
    }
    if let Some(first) = devices.first_mut() {
        first.separator_before = true;
    }
    let mut tabs = vec![tab(ISSUE_TAB.to_string(), ComposerTabKind::Issue, copy.issue.clone())];
    tabs.extend(agents);
    tabs.extend(devices);
    let selected = match picked {
        Some((value, ..)) => value.to_string(),
        None => tabs.iter().find(|tab| tab.kind == ComposerTabKind::Agent).map_or_else(|| ISSUE_TAB.to_string(), |tab| tab.value.clone()),
    };
    ComposerTabs { tabs, selected, state, notice }
}

/// One place of the top row (#EXP-2974).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerPlace {
    /// What it stands for; None = the device picker while no device is picked.
    pub value: Option<String>,
    pub kind: ComposerTabKind,
    pub label: String,
    pub separator_before: bool,
    /// The recipient: the selected look, and the tick in its menu.
    pub selected: bool,
    /// None = a tab: a press selects `value`. Else a picker: a press only
    /// opens the menu of these values.
    pub menu: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComposerRow {
    /// The three fixed places instead of one tab per target.
    pub grouped: bool,
    pub places: Vec<ComposerPlace>,
}

/// TS `composerRow`: the top row over [`composer_tabs`]. `fits` = every tab,
/// at its natural width, fits the row's room (unmeasured = true). A target
/// that is not ready is no row of its menu.
pub fn composer_row(composed: &ComposerTabs, form_factor: ComposerFormFactor, fits: bool) -> ComposerRow {
    let ComposerTabs { tabs, selected, state, .. } = composed;
    let spec = &*NEW_COMPOSER;
    let limit = match form_factor {
        ComposerFormFactor::Wide => spec.tabs.max_visible.wide,
        ComposerFormFactor::Phone => spec.tabs.max_visible.phone,
    };
    if tabs.len() <= 1 || (fits && tabs.len() <= limit) {
        let places = tabs
            .iter()
            .map(|tab| ComposerPlace {
                value: Some(tab.value.clone()),
                kind: tab.kind,
                label: tab.label.clone(),
                separator_before: tab.separator_before,
                selected: tab.value == *selected,
                menu: None,
            })
            .collect();
        return ComposerRow { grouped: false, places };
    }
    let places = [ComposerTabKind::Issue, ComposerTabKind::Agent, ComposerTabKind::Device]
        .into_iter()
        .filter_map(|kind| {
            let own: Vec<&ComposerTab> = tabs.iter().filter(|tab| tab.kind == kind).collect();
            let first = *own.first()?;
            let current = own.iter().copied().find(|tab| tab.value == *selected);
            // An unpicked device place names no machine; an agent place, the default.
            let shown = current.or((kind != ComposerTabKind::Device).then_some(first));
            let listed = |tab: &&&ComposerTab| tab.value != *selected || *state == ComposerTargetState::Ready;
            Some(ComposerPlace {
                value: shown.map(|tab| tab.value.clone()),
                kind,
                label: shown.map_or_else(|| spec.copy.device.clone(), |tab| tab.label.clone()),
                separator_before: false,
                selected: current.is_some(),
                menu: (kind != ComposerTabKind::Issue).then(|| own.iter().filter(listed).map(|tab| tab.value.clone()).collect()),
            })
        })
        .collect();
    ComposerRow { grouped: true, places }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ComposerFieldMode {
    Pick,
    Read,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComposerField {
    pub id: String,
    pub mode: ComposerFieldMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ComposerAction {
    Create,
    Send,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComposerBottomRow {
    pub fields: Vec<ComposerField>,
    /// The primary action at the far right, after `+`.
    pub action: ComposerAction,
}

/// TS `composerBottomRow`: the bottom row under the text for the selected
/// tab. `pins_model` = an agent whose definition pins a model (`assistant`
/// changes nothing: its device and account are read-only like any agent's).
pub fn composer_bottom_row(kind: ComposerTabKind, pins_model: bool) -> ComposerBottomRow {
    let row = &NEW_COMPOSER.bottom_row;
    let fields = |ids: &[String], mode: &dyn Fn(&str) -> ComposerFieldMode| {
        ids.iter().map(|id| ComposerField { id: id.clone(), mode: mode(id) }).collect()
    };
    match kind {
        ComposerTabKind::Issue => ComposerBottomRow { fields: fields(&row.issue, &|_| ComposerFieldMode::Pick), action: ComposerAction::Create },
        ComposerTabKind::Device => ComposerBottomRow { fields: fields(&row.device, &|_| ComposerFieldMode::Pick), action: ComposerAction::Send },
        ComposerTabKind::Agent => ComposerBottomRow {
            fields: fields(&row.agent, &|id| if id == "model" && !pins_model { ComposerFieldMode::Pick } else { ComposerFieldMode::Read }),
            action: ComposerAction::Send,
        },
    }
}

/// The team filter's state: every team or the picked ids (in team order).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TeamFilter {
    #[default]
    All,
    Teams(Vec<String>),
}

impl TeamFilter {
    /// The wire form: `"all"` or the ids.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            TeamFilter::All => serde_json::Value::String(NEW_COMPOSER.team_filter.all_value.clone()),
            TeamFilter::Teams(ids) => serde_json::json!(ids),
        }
    }

    /// `"all"` or an array of ids; anything else = All.
    pub fn from_json(value: &serde_json::Value) -> Self {
        match value.as_array() {
            Some(ids) => {
                let ids: Vec<String> = ids.iter().filter_map(|id| id.as_str().map(str::to_string)).collect();
                if ids.is_empty() {
                    TeamFilter::All
                } else {
                    TeamFilter::Teams(ids)
                }
            }
            None => TeamFilter::All,
        }
    }

    /// The row `id` is checked (All = only the All row).
    pub fn checked(&self, id: &str) -> bool {
        match self {
            TeamFilter::All => id == NEW_COMPOSER.team_filter.all_value,
            TeamFilter::Teams(ids) => ids.iter().any(|t| t == id),
        }
    }
}

/// TS `teamFilterPick`: a pick in the team filter.
pub fn team_filter_pick(current: &TeamFilter, pick: &str, team_ids: &[String]) -> TeamFilter {
    if pick == NEW_COMPOSER.team_filter.all_value {
        return TeamFilter::All;
    }
    if !team_ids.iter().any(|id| id == pick) {
        return current.clone();
    }
    let next: Vec<String> = match current {
        TeamFilter::All => return TeamFilter::Teams(vec![pick.to_string()]),
        TeamFilter::Teams(ids) if ids.iter().any(|id| id == pick) => ids.iter().filter(|id| *id != pick).cloned().collect(),
        TeamFilter::Teams(ids) => ids.iter().cloned().chain(std::iter::once(pick.to_string())).collect(),
    };
    let ordered: Vec<String> = team_ids.iter().filter(|id| next.contains(id)).cloned().collect();
    if ordered.is_empty() || ordered.len() == team_ids.len() {
        TeamFilter::All
    } else {
        TeamFilter::Teams(ordered)
    }
}

/// #EXP-2782 TS `teamFilterShown` (`teamFilterShownCases`): the team filter
/// shows only where it changes something: the issue tab and a device tab
/// (a plain chat), with more than one team. The Assistant and a team agent
/// have no team scope.
pub fn team_filter_shown(kind: ComposerTabKind, team_count: usize) -> bool {
    kind != ComposerTabKind::Agent && team_count > 1
}

/// TS `teamFilterLabel`: the filter's trigger label over `(id, name)` teams.
pub fn team_filter_label(current: &TeamFilter, teams: &[(String, String)]) -> String {
    let copy = &NEW_COMPOSER.copy;
    let TeamFilter::Teams(ids) = current else {
        return copy.all_teams.clone();
    };
    let names: Vec<&str> = teams.iter().filter(|(id, _)| ids.contains(id)).map(|(_, name)| name.as_str()).collect();
    if names.len() == 1 {
        return names[0].to_string();
    }
    copy.teams_count.replace("{count}", &names.len().to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ComposerDismiss {
    Escape,
    Close,
    Outside,
    Discard,
    Sent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ComposerDismissResult {
    /// The draft row survives.
    pub keep: bool,
    /// The "Draft saved · Reopen" toast shows.
    pub toast: bool,
}

/// TS `composerDismiss`: what closing the composer does to its draft.
pub fn composer_dismiss(how: ComposerDismiss, has_content: bool) -> ComposerDismissResult {
    match how {
        ComposerDismiss::Discard | ComposerDismiss::Sent => ComposerDismissResult { keep: false, toast: false },
        _ => ComposerDismissResult { keep: has_content, toast: has_content },
    }
}

/// TS `composerHasContent`: text, a title or a file (picks alone never).
pub fn composer_has_content(text: &str, title: Option<&str>, attachment_ids: &[String]) -> bool {
    !text.trim().is_empty() || title.is_some_and(|title| !title.trim().is_empty()) || !attachment_ids.is_empty()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ComposerPresentation {
    Fullscreen,
    Sheet,
    Floating,
    Expanded,
    Inline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ComposerHost {
    #[default]
    Dialog,
    Home,
}

/// TS `composerPresentation` (plan v4): a phone docks it as a sheet, the
/// Issue tab alone full screen; md+ the home page hosts it inline, every
/// other opener floats it.
pub fn composer_presentation(
    form_factor: ComposerFormFactor,
    expanded: bool,
    host: ComposerHost,
    kind: ComposerTabKind,
) -> ComposerPresentation {
    if form_factor == ComposerFormFactor::Phone {
        return if kind == ComposerTabKind::Issue { ComposerPresentation::Fullscreen } else { ComposerPresentation::Sheet };
    }
    if expanded {
        return ComposerPresentation::Expanded;
    }
    match host {
        ComposerHost::Home => ComposerPresentation::Inline,
        ComposerHost::Dialog => ComposerPresentation::Floating,
    }
}

/// The text field's placeholder for the selected tab.
pub fn composer_placeholder(tab: Option<&ComposerTab>) -> String {
    let copy = &NEW_COMPOSER.copy;
    match tab {
        Some(tab) if tab.kind == ComposerTabKind::Agent => copy.agent_placeholder.replace("{name}", &tab.label),
        Some(tab) if tab.kind == ComposerTabKind::Device => copy.device_placeholder.replace("{device}", &tab.label),
        _ => copy.description_placeholder.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn fixture() -> Value {
        serde_json::from_str(NEW_COMPOSER_JSON).unwrap()
    }

    fn cases(block: &str) -> Vec<Value> {
        let cases = fixture()[block].as_array().unwrap().clone();
        assert!(!cases.is_empty(), "{block}");
        cases
    }

    #[test]
    fn the_spec_parses() {
        let spec = &*NEW_COMPOSER;
        assert_eq!(spec.copy.all_teams, "All teams");
        assert_eq!(spec.tabs.max_visible.wide, 7);
    }

    #[test]
    fn replays_tabs_cases() {
        for case in cases("tabsCases") {
            let input = &case["input"];
            let rows: Vec<AgentDefRow> = input["agents"]
                .as_array()
                .unwrap()
                .iter()
                .map(|agent| {
                    serde_json::from_value(json!({
                        "id": agent["id"], "role": agent["role"], "owner_id": agent["ownerId"],
                        "name": agent["name"], "sort_order": agent["sortOrder"],
                    }))
                    .unwrap()
                })
                .collect();
            let devices: Vec<ComposerTabsDevice> = serde_json::from_value(input["devices"].clone()).unwrap();
            let tabs = composer_tabs(
                &rows,
                ComposerTabsInput {
                    me: input["me"].as_str(),
                    devices: &devices,
                    picked: input["picked"].as_str(),
                    picked_name: input["pickedName"].as_str(),
                    agents_loaded: input["agentsLoaded"].as_bool().unwrap_or(true),
                    devices_loaded: input["devicesLoaded"].as_bool().unwrap_or(true),
                },
            );
            assert_eq!(serde_json::to_value(&tabs).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_row_cases() {
        for case in cases("rowCases") {
            let input = &case["input"];
            let tabs = input["tabs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|tab| ComposerTab {
                    value: tab["value"].as_str().unwrap().to_string(),
                    kind: serde_json::from_value(tab["kind"].clone()).unwrap(),
                    label: tab["label"].as_str().unwrap().to_string(),
                    separator_before: tab["separatorBefore"].as_bool().unwrap(),
                })
                .collect();
            let composed = ComposerTabs {
                tabs,
                selected: input["selected"].as_str().unwrap().to_string(),
                state: input.get("state").map(|state| serde_json::from_value(state.clone()).unwrap()).unwrap_or_default(),
                notice: None,
            };
            let form: ComposerFormFactor = serde_json::from_value(input["formFactor"].clone()).unwrap();
            let row = composer_row(&composed, form, input["fits"].as_bool().unwrap());
            assert_eq!(serde_json::to_value(&row).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_bottom_row_cases() {
        for case in cases("bottomRowCases") {
            let input = &case["input"];
            let kind: ComposerTabKind = serde_json::from_value(input["kind"].clone()).unwrap();
            let row = composer_bottom_row(kind, input["pinsModel"].as_bool() == Some(true));
            assert_eq!(serde_json::to_value(&row).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    fn strings(value: &Value) -> Vec<String> {
        value.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn replays_team_filter_cases() {
        for case in cases("teamFilterCases") {
            let input = &case["input"];
            let current = TeamFilter::from_json(&input["current"]);
            let next = team_filter_pick(&current, input["pick"].as_str().unwrap(), &strings(&input["teamIds"]));
            assert_eq!(next.to_json(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_team_filter_shown_cases() {
        let all = cases("teamFilterShownCases");
        assert!(!all.is_empty());
        for case in all {
            let input = &case["input"];
            let kind: ComposerTabKind = serde_json::from_value(input["kind"].clone()).unwrap();
            let shown = team_filter_shown(kind, input["teamCount"].as_u64().unwrap() as usize);
            assert_eq!(json!(shown), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_team_label_cases() {
        for case in cases("teamLabelCases") {
            let input = &case["input"];
            let teams: Vec<(String, String)> = input["teams"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| (t["id"].as_str().unwrap().to_string(), t["name"].as_str().unwrap().to_string()))
                .collect();
            let label = team_filter_label(&TeamFilter::from_json(&input["current"]), &teams);
            assert_eq!(json!(label), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_dismiss_cases() {
        for case in cases("dismissCases") {
            let input = &case["input"];
            let how: ComposerDismiss = serde_json::from_value(input["how"].clone()).unwrap();
            let result = composer_dismiss(how, input["hasContent"].as_bool().unwrap());
            assert_eq!(serde_json::to_value(result).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_content_cases() {
        for case in cases("contentCases") {
            let input = &case["input"];
            let files = input.get("attachmentIds").map(strings).unwrap_or_default();
            let has = composer_has_content(input["text"].as_str().unwrap(), input["title"].as_str(), &files);
            assert_eq!(json!(has), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn replays_presentation_cases() {
        for case in cases("presentationCases") {
            let input = &case["input"];
            let form: ComposerFormFactor = serde_json::from_value(input["formFactor"].clone()).unwrap();
            let host: ComposerHost = serde_json::from_value(input["host"].clone()).unwrap();
            let kind: ComposerTabKind = serde_json::from_value(input["kind"].clone()).unwrap();
            let presentation = composer_presentation(form, input["expanded"].as_bool().unwrap(), host, kind);
            assert_eq!(serde_json::to_value(presentation).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn the_placeholder_follows_the_tab() {
        let tab = |kind, label: &str| ComposerTab { value: String::new(), kind, label: label.into(), separator_before: false };
        assert_eq!(composer_placeholder(Some(&tab(ComposerTabKind::Agent, "Builder"))), "Message Builder…");
        assert_eq!(composer_placeholder(Some(&tab(ComposerTabKind::Device, "mint"))), "What should we build on mint?");
        assert_eq!(composer_placeholder(None), "Add description…");
    }
}
