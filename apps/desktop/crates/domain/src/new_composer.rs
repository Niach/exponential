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
    pub dot: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewComposerCopy {
    pub issue: String,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComposerTabs {
    /// In the row, in order.
    pub visible: Vec<ComposerTab>,
    /// In the `···` menu, in order.
    pub overflow: Vec<ComposerTab>,
    /// The selected tab's value (never empty).
    pub selected: String,
}

impl ComposerTabs {
    pub fn selected_tab(&self) -> Option<&ComposerTab> {
        self.visible.iter().chain(self.overflow.iter()).find(|tab| tab.value == self.selected)
    }
}

pub const ISSUE_TAB: &str = "issue";

pub fn agent_tab(id: &str) -> String {
    format!("agent:{id}")
}

pub fn device_tab(id: &str) -> String {
    format!("device:{id}")
}

/// TS `composerTabs`: the top row for a viewer. `picked` = the last pick or
/// the opener's seed (None / unknown = the default: the Assistant, else the
/// first agent, else Issue).
pub fn composer_tabs<'a>(
    agents: impl IntoIterator<Item = &'a AgentDefRow>,
    me: Option<&str>,
    devices: &[ComposerTabsDevice],
    picked: Option<&str>,
    form_factor: ComposerFormFactor,
) -> ComposerTabs {
    let spec = &*NEW_COMPOSER;
    let tab = |value: String, kind, label: String| ComposerTab { value, kind, label, separator_before: false };
    let mut all = vec![tab(ISSUE_TAB.to_string(), ComposerTabKind::Issue, spec.copy.issue.clone())];
    all.extend(
        ordered_agents(agents, me)
            .into_iter()
            .map(|agent| tab(agent_tab(&agent.id), ComposerTabKind::Agent, agent.name.clone().unwrap_or_default())),
    );
    all.extend(devices.iter().filter(|device| device.online && device.coding).enumerate().map(|(index, device)| ComposerTab {
        separator_before: index == 0,
        ..tab(device_tab(&device.id), ComposerTabKind::Device, device.name.clone())
    }));
    let selected = match picked.filter(|picked| all.iter().any(|tab| tab.value == *picked)) {
        Some(picked) => picked.to_string(),
        None => all.iter().find(|tab| tab.kind == ComposerTabKind::Agent).map_or_else(|| ISSUE_TAB.to_string(), |tab| tab.value.clone()),
    };
    let limit = match form_factor {
        ComposerFormFactor::Wide => spec.tabs.max_visible.wide,
        ComposerFormFactor::Phone => spec.tabs.max_visible.phone,
    };
    if all.len() <= limit {
        return ComposerTabs { visible: all, overflow: Vec::new(), selected };
    }
    let mut visible: Vec<ComposerTab> = all[..limit].to_vec();
    // The selected tab is never hidden: it takes the last visible place.
    if !visible.iter().any(|tab| tab.value == selected) {
        if let Some(tab) = all.iter().find(|tab| tab.value == selected) {
            visible[limit - 1] = tab.clone();
        }
    }
    // A divider only before the first device the row actually shows.
    let mut seen_device = false;
    for tab in &mut visible {
        let is_device = tab.kind == ComposerTabKind::Device;
        tab.separator_before = is_device && !seen_device;
        seen_device |= is_device;
    }
    let overflow = all
        .iter()
        .filter(|tab| !visible.iter().any(|shown| shown.value == tab.value))
        .map(|tab| ComposerTab { separator_before: false, ..tab.clone() })
        .collect();
    ComposerTabs { visible, overflow, selected }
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
        assert_eq!(spec.test_ids.dot, "new-button-draft-dot");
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
            let form: ComposerFormFactor = serde_json::from_value(input["formFactor"].clone()).unwrap();
            let tabs = composer_tabs(&rows, input["me"].as_str(), &devices, input["picked"].as_str(), form);
            assert_eq!(serde_json::to_value(&tabs).unwrap(), case["expected"], "{}", case["name"]);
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
