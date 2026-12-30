//! #EXP-2305 (`packages/domain-contract/fixtures/device-sharing.json`, TS
//! reference `src/device-sharing.ts`): a device's Teams section, three rows
//! (Sessions, CI, Members' Assistants), each ONE multiple genUI Select. The
//! pure rules the desktop's device settings and the CLI read, replayed
//! below against every case list of the fixture.

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{json, Value};

const FIXTURE_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/device-sharing.json");

/// `copy.sessions` / `copy.ci`.
#[derive(Debug, Clone, Deserialize)]
pub struct RowCopy {
    pub label: String,
    pub description: String,
}

/// `copy.assistants` (its label is member-space.json `copy.optIn`).
#[derive(Debug, Clone, Deserialize)]
pub struct AssistantsCopy {
    pub description: String,
}

/// `copy`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceTeamsCopy {
    pub section: String,
    pub sessions: RowCopy,
    pub ci: RowCopy,
    pub assistants: AssistantsCopy,
    pub no_teams: String,
    pub none: String,
    pub all: String,
}

/// `testIds`.
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceTeamsTestIds {
    pub section: String,
    pub sessions: String,
    pub ci: String,
    pub assistants: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceTeamsSpec {
    pub copy: DeviceTeamsCopy,
    pub test_ids: DeviceTeamsTestIds,
    /// The longest text of several team names.
    pub names_max: usize,
}

pub static DEVICE_TEAMS: LazyLock<DeviceTeamsSpec> =
    LazyLock::new(|| serde_json::from_str(FIXTURE_JSON).expect("device-sharing.json parses"));

/// What the Teams section renders (`sectionCases`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceTeamsSection {
    Hidden,
    NoTeams,
    Rows,
}

impl DeviceTeamsSection {
    pub fn key(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::NoTeams => "noTeams",
            Self::Rows => "rows",
        }
    }
}

/// `deviceTeamsSection`: a device not yours = none; no team = the line.
pub fn device_teams_section(mine: bool, teams: usize) -> DeviceTeamsSection {
    if !mine {
        DeviceTeamsSection::Hidden
    } else if teams > 0 {
        DeviceTeamsSection::Rows
    } else {
        DeviceTeamsSection::NoTeams
    }
}

/// A row of the section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceTeamsRowId {
    Sessions,
    Ci,
    Assistants,
}

impl DeviceTeamsRowId {
    pub fn key(self) -> &'static str {
        match self {
            Self::Sessions => "sessions",
            Self::Ci => "ci",
            Self::Assistants => "assistants",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "sessions" => Some(Self::Sessions),
            "ci" => Some(Self::Ci),
            "assistants" => Some(Self::Assistants),
            _ => None,
        }
    }

    /// The row's test id (`testIds.<row>`).
    pub fn test_id(self) -> &'static str {
        let ids = &DEVICE_TEAMS.test_ids;
        match self {
            Self::Sessions => &ids.sessions,
            Self::Ci => &ids.ci,
            Self::Assistants => &ids.assistants,
        }
    }
}

/// `deviceTeamsRowCopy`: the row's label and (enabled) description.
pub fn device_teams_row_copy(id: DeviceTeamsRowId) -> (&'static str, &'static str) {
    let copy = &DEVICE_TEAMS.copy;
    match id {
        DeviceTeamsRowId::Sessions => (&copy.sessions.label, &copy.sessions.description),
        DeviceTeamsRowId::Ci => (&copy.ci.label, &copy.ci.description),
        DeviceTeamsRowId::Assistants => (&crate::member_space::MEMBER_SPACE.copy.opt_in, &copy.assistants.description),
    }
}

/// One row as `deviceTeamRows` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceTeamsRow {
    pub id: DeviceTeamsRowId,
    pub disabled: bool,
    /// Replaces the row's description while disabled.
    pub description: Option<String>,
    /// `assistants`: the team ids it may pick (the others offer every team).
    pub options: Option<Vec<String>>,
}

/// `deviceTeamRows`: the section's rows, in order. `assistants_disabled` =
/// member-space `optInRow`'s detail when disabled; `team_ids` = the
/// viewer's team ids in their order (`None` = `shared_team_ids` as is).
pub fn device_team_rows(
    kind: Option<&str>,
    platform: Option<&str>,
    shared_team_ids: &[String],
    runner_team_ids: &[String],
    assistants_disabled: Option<&str>,
    team_ids: Option<&[String]>,
) -> Vec<DeviceTeamsRow> {
    let mut rows = vec![DeviceTeamsRow { id: DeviceTeamsRowId::Sessions, disabled: false, description: None, options: None }];
    // phone-runner.json: a phone runs no CI and hosts no member spaces.
    if kind == Some("phone") {
        return rows;
    }
    rows.push(if crate::ci_run::runner_unsupported(kind, platform) && runner_team_ids.is_empty() {
        DeviceTeamsRow { id: DeviceTeamsRowId::Ci, disabled: true, description: Some(crate::ci_run::runner_copy("notice.unsupported.title").to_string()), options: None }
    } else {
        DeviceTeamsRow { id: DeviceTeamsRowId::Ci, disabled: false, description: None, options: None }
    });
    let options: Vec<String> = match team_ids {
        Some(ids) => ids.iter().filter(|id| shared_team_ids.contains(id)).cloned().collect(),
        None => shared_team_ids.to_vec(),
    };
    if !options.is_empty() {
        rows.push(DeviceTeamsRow {
            id: DeviceTeamsRowId::Assistants,
            disabled: assistants_disabled.is_some(),
            description: assistants_disabled.map(str::to_string),
            options: Some(options),
        });
    }
    rows
}

/// A team as the pickers read it (the viewer's order).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceTeam {
    pub id: String,
    pub name: String,
    /// The team's picture url; `None` = initials.
    #[serde(default)]
    pub image: Option<String>,
}

/// `deviceTeamsSelect` (`selectCases`): the row's genUI Select node props.
/// `options` = the team ids it offers (`None`: every team).
pub fn device_teams_select(row: DeviceTeamsRowId, teams: &[DeviceTeam], team_ids: &[String], options: Option<&[String]>, disabled: bool) -> Value {
    let offered: Vec<&DeviceTeam> = teams.iter().filter(|team| options.is_none_or(|ids| ids.contains(&team.id))).collect();
    let (label, _) = device_teams_row_copy(row);
    let copy = &DEVICE_TEAMS.copy;
    let value: Vec<&str> = offered.iter().filter(|team| team_ids.contains(&team.id)).map(|team| team.id.as_str()).collect();
    let mut props = json!({
        "triggerVariant": "button",
        "name": row.key(),
        "label": label,
        "title": label,
        "placeholder": copy.none,
        "multiple": true,
        "value": value.join(","),
        "countLabel": device_teams_names(&offered.iter().filter(|team| team_ids.contains(&team.id)).map(|team| team.name.as_str()).collect::<Vec<_>>()),
        "options": offered.iter().map(|team| json!({"label": team.name, "value": team.id, "image": team.image.clone().unwrap_or_default()})).collect::<Vec<_>>(),
    });
    if offered.len() > 1 {
        props["presets"] = json!([{"label": copy.all}]);
    }
    if disabled {
        props["disabled"] = json!(true);
    }
    props
}

/// `deviceTeamsChange` (`changeCases`): the Select's `change {value}` (a
/// comma list or a list) as the row's new set, in option order.
pub fn device_teams_change(teams: &[DeviceTeam], value: &Value) -> Vec<String> {
    let raw: Vec<String> = match value {
        Value::String(text) => text.split(',').map(str::to_string).collect(),
        Value::Array(items) => items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    };
    let picked: Vec<&str> = raw.iter().map(|id| id.trim()).filter(|id| !id.is_empty()).collect();
    teams.iter().filter(|team| picked.contains(&team.id.as_str())).map(|team| team.id.clone()).collect()
}

/// `deviceTeamsLabel` (`labelCases`): No teams, a name, All teams, or
/// the names.
pub fn device_teams_label(teams: &[DeviceTeam], team_ids: &[String]) -> String {
    let copy = &DEVICE_TEAMS.copy;
    let picked: Vec<&DeviceTeam> = teams.iter().filter(|team| team_ids.contains(&team.id)).collect();
    match picked.len() {
        0 => copy.none.clone(),
        1 => picked[0].name.clone(),
        n if n == teams.len() => copy.all.clone(),
        _ => device_teams_names(&picked.iter().map(|team| team.name.as_str()).collect::<Vec<_>>()),
    }
}

/// `deviceTeamsNames` (`namesCases`): several picked teams by name, every
/// name while they fit `namesMax`, else the first and the number of the
/// others.
pub fn device_teams_names(names: &[&str]) -> String {
    let [first, others @ ..] = names else { return String::new() };
    if others.is_empty() {
        return first.to_string();
    }
    let all = names.join(", ");
    if all.chars().count() <= DEVICE_TEAMS.names_max {
        return all;
    }
    let rest = format!(" +{}", others.len());
    format!("{}{rest}", crate::settings_dialog::clip_text(first, DEVICE_TEAMS.names_max - rest.len()))
}

/// What a picker change asks before its write (`confirmCases`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceTeamsConfirm {
    /// device-sandbox.json `copy.share*` ({team} = the first added team).
    Share { team: String },
    /// prompts.json `unshare-device` ({team} = the removed teams' label).
    Unshare { team: String },
    /// member-space.json `copy.optIn*`.
    OptIn,
}

/// `deviceTeamsConfirm`: the asks of one change, in order (removal first).
pub fn device_teams_confirm(
    row: DeviceTeamsRowId,
    prev: &[String],
    next: &[String],
    shared_team_ids: &[String],
    sandbox: bool,
    teams: &[DeviceTeam],
) -> Vec<DeviceTeamsConfirm> {
    let added: Vec<String> = next.iter().filter(|id| !prev.contains(id)).cloned().collect();
    let removed: Vec<String> = prev.iter().filter(|id| !next.contains(id)).cloned().collect();
    let mut asks = Vec::new();
    match row {
        DeviceTeamsRowId::Sessions => {
            if !removed.is_empty() {
                asks.push(DeviceTeamsConfirm::Unshare { team: device_teams_label(teams, &removed) });
            }
            if !added.is_empty() && shared_team_ids.is_empty() && !sandbox {
                let first = teams.iter().find(|team| added.contains(&team.id));
                asks.push(DeviceTeamsConfirm::Share { team: first.map(|team| team.name.clone()).unwrap_or_default() });
            }
        }
        DeviceTeamsRowId::Assistants if !added.is_empty() => asks.push(DeviceTeamsConfirm::OptIn),
        _ => {}
    }
    asks
}

/// The per-team writes of a `sessions` / `assistants` change: (team, on),
/// removals first, each in `prev` / `next` order.
pub fn device_teams_toggles(prev: &[String], next: &[String]) -> Vec<(String, bool)> {
    let removed = prev.iter().filter(|id| !next.contains(id)).map(|id| (id.clone(), false));
    let added = next.iter().filter(|id| !prev.contains(id)).map(|id| (id.clone(), true));
    removed.chain(added).collect()
}

/// `devicePickup` (`pickupCases`): (allowed, sandboxed). The owner is never
/// restricted on their own device; a teammate only in a shared team.
pub fn device_pickup(owner: bool, team_id: &str, shared_team_ids: &[String]) -> (bool, bool) {
    if owner {
        (true, false)
    } else if shared_team_ids.iter().any(|id| id == team_id) {
        (true, true)
    } else {
        (false, false)
    }
}

/// `runnerServes` (`dispatchCases`): a device runs team `team_id`'s CI and
/// eCode jobs only while its `runner_team_ids` holds it.
pub fn runner_serves(runner_team_ids: &[String], team_id: &str) -> bool {
    runner_team_ids.iter().any(|id| id == team_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE_JSON).unwrap()
    }

    fn strings(value: &Value) -> Vec<String> {
        value.as_array().map(|items| items.iter().map(|item| item.as_str().unwrap().to_string()).collect()).unwrap_or_default()
    }

    fn teams() -> Vec<DeviceTeam> {
        serde_json::from_value(fixture()["world"]["teams"].clone()).unwrap()
    }

    fn cases(key: &str) -> Vec<Value> {
        let cases = fixture()[key].as_array().unwrap().clone();
        assert!(!cases.is_empty(), "{key}");
        cases
    }

    #[test]
    fn the_copy_is_the_fixture_s() {
        let fx = fixture();
        let copy = &DEVICE_TEAMS.copy;
        assert_eq!(copy.section, fx["copy"]["section"].as_str().unwrap());
        assert_eq!(copy.no_teams, fx["copy"]["noTeams"].as_str().unwrap());
        assert_eq!(device_teams_row_copy(DeviceTeamsRowId::Sessions).0, "Sessions");
        assert_eq!(device_teams_row_copy(DeviceTeamsRowId::Ci).1, fx["copy"]["ci"]["description"].as_str().unwrap());
        assert_eq!(device_teams_row_copy(DeviceTeamsRowId::Assistants), ("Members' Assistants", fx["copy"]["assistants"]["description"].as_str().unwrap()));
        assert_eq!(DeviceTeamsRowId::Ci.test_id(), "device-teams-ci");
        assert_eq!(DEVICE_TEAMS.test_ids.section, "device-teams");
    }

    #[test]
    fn section_cases() {
        for case in cases("sectionCases") {
            let got = device_teams_section(case["mine"].as_bool().unwrap(), case["teams"].as_u64().unwrap() as usize);
            assert_eq!(got.key(), case["expect"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn row_cases() {
        for case in cases("rowCases") {
            let input = &case["input"];
            let rows = device_team_rows(
                input["kind"].as_str(),
                input["platform"].as_str(),
                &strings(&input["sharedTeamIds"]),
                &strings(&input["runnerTeamIds"]),
                input["assistantsDisabled"].as_str(),
                None,
            );
            let got: Vec<Value> = rows
                .iter()
                .map(|row| {
                    let mut out = json!({"id": row.id.key(), "disabled": row.disabled});
                    if let Some(description) = &row.description {
                        out["description"] = json!(description);
                    }
                    if let Some(options) = &row.options {
                        out["options"] = json!(options);
                    }
                    out
                })
                .collect();
            assert_eq!(Value::Array(got), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn rows_offer_assistants_in_the_viewer_s_team_order() {
        let shared = vec!["t3".to_string(), "t1".to_string()];
        let order = vec!["t1".to_string(), "t2".to_string(), "t3".to_string()];
        let rows = device_team_rows(Some("server"), Some("linux"), &shared, &[], None, Some(&order));
        assert_eq!(rows[2].options.as_deref(), Some(&["t1".to_string(), "t3".to_string()][..]));
    }

    #[test]
    fn select_cases() {
        let teams = teams();
        for case in cases("selectCases") {
            let input = &case["input"];
            let row = DeviceTeamsRowId::from_key(input["row"].as_str().unwrap()).unwrap();
            let options = input.get("options").map(strings);
            let got = device_teams_select(row, &teams, &strings(&input["teamIds"]), options.as_deref(), input["disabled"].as_bool().unwrap());
            assert_eq!(got, case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn change_cases() {
        let teams = teams();
        for case in cases("changeCases") {
            assert_eq!(device_teams_change(&teams, &case["input"]["value"]), strings(&case["expect"]), "{}", case["name"]);
        }
    }

    #[test]
    fn label_cases() {
        let teams = teams();
        for case in cases("labelCases") {
            assert_eq!(device_teams_label(&teams, &strings(&case["input"]["teamIds"])), case["expect"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn names_cases() {
        for case in cases("namesCases") {
            let names = strings(&case["names"]);
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            assert_eq!(device_teams_names(&names), case["expect"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn confirm_cases() {
        let teams = teams();
        for case in cases("confirmCases") {
            let input = &case["input"];
            let row = DeviceTeamsRowId::from_key(input["row"].as_str().unwrap()).unwrap();
            let got: Vec<Value> = device_teams_confirm(
                row,
                &strings(&input["prev"]),
                &strings(&input["next"]),
                &strings(&input["sharedTeamIds"]),
                input["sandbox"].as_bool().unwrap(),
                &teams,
            )
            .into_iter()
            .map(|ask| match ask {
                DeviceTeamsConfirm::Share { team } => json!({"kind": "share", "team": team}),
                DeviceTeamsConfirm::Unshare { team } => json!({"kind": "unshare", "team": team}),
                DeviceTeamsConfirm::OptIn => json!({"kind": "optIn"}),
            })
            .collect();
            assert_eq!(Value::Array(got), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn toggles_write_removals_first() {
        let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        assert_eq!(device_teams_toggles(&ids(&["t1"]), &ids(&["t2", "t3"])), vec![("t1".into(), false), ("t2".into(), true), ("t3".into(), true)]);
        assert!(device_teams_toggles(&ids(&["t1"]), &ids(&["t1"])).is_empty());
    }

    #[test]
    fn pickup_cases() {
        for case in cases("pickupCases") {
            let input = &case["input"];
            let (allowed, sandboxed) = device_pickup(input["owner"].as_bool().unwrap(), input["teamId"].as_str().unwrap(), &strings(&input["sharedTeamIds"]));
            assert_eq!(json!({"allowed": allowed, "sandboxed": sandboxed}), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn dispatch_cases() {
        for case in cases("dispatchCases") {
            let input = &case["input"];
            let got = runner_serves(&strings(&input["runnerTeamIds"]), input["teamId"].as_str().unwrap());
            assert_eq!(got, case["expect"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn the_unshare_prompt_reads_the_label() {
        let teams = teams();
        let prompt = crate::prompts::unshare_device(&device_teams_label(&teams, &["t1".to_string(), "t2".to_string()]));
        assert_eq!(prompt.title, "Stop sharing with \"Exponential +1\"?");
    }
}
