//! #EXP-2305 (`packages/domain-contract/fixtures/device-sharing.json`, TS
//! reference `src/device-sharing.ts`): a device's teams: Sessions
//! (`shared_team_ids`), CI (`runner_team_ids`) and Members' Assistants
//! (`assistant_team_ids`), each one compact team picker (the scope picker's
//! `devicePick` arm). The pure rules the device settings' Teams section, the
//! CLI's `devices share|unshare` and the daemon's pickup read; replayed below
//! against every case list of the fixture.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::ci_run::{runner_copy, runner_unsupported};
use crate::scope_picker::{scope_device_label, ScopeTeam};

const FIXTURE_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/device-sharing.json");

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceTeamsRowCopy {
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceTeamsAssistantsCopy {
    pub description: String,
}

/// `copy`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceTeamsCopy {
    pub section: String,
    pub sessions: DeviceTeamsRowCopy,
    pub ci: DeviceTeamsRowCopy,
    pub assistants: DeviceTeamsAssistantsCopy,
    pub no_teams: String,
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
pub struct DeviceSharingSpec {
    pub copy: DeviceTeamsCopy,
    pub test_ids: DeviceTeamsTestIds,
}

pub static DEVICE_SHARING: LazyLock<DeviceSharingSpec> =
    LazyLock::new(|| serde_json::from_str(FIXTURE_JSON).expect("device-sharing.json parses"));

/// Which state the Teams section of a device's settings renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceTeamsSection {
    Hidden,
    NoTeams,
    Rows,
}

/// `sectionCases`: a device not yours = no section; no team = the line.
pub fn device_teams_section(mine: bool, teams: usize) -> DeviceTeamsSection {
    match (mine, teams) {
        (false, _) => DeviceTeamsSection::Hidden,
        (true, 0) => DeviceTeamsSection::NoTeams,
        (true, _) => DeviceTeamsSection::Rows,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceTeamsRowId {
    Sessions,
    Ci,
    Assistants,
}

impl DeviceTeamsRowId {
    /// The row's test id (`testIds`).
    pub fn test_id(self) -> &'static str {
        let ids = &DEVICE_SHARING.test_ids;
        match self {
            Self::Sessions => &ids.sessions,
            Self::Ci => &ids.ci,
            Self::Assistants => &ids.assistants,
        }
    }

    /// The row's label: `copy.<row>.label`, member-space.json `copy.optIn`
    /// for `assistants`.
    pub fn label(self) -> &'static str {
        let copy = &DEVICE_SHARING.copy;
        match self {
            Self::Sessions => &copy.sessions.label,
            Self::Ci => &copy.ci.label,
            Self::Assistants => &crate::member_space::MEMBER_SPACE.copy.opt_in,
        }
    }

    /// The row's description (a disabled row's replaces it).
    pub fn description(self) -> &'static str {
        let copy = &DEVICE_SHARING.copy;
        match self {
            Self::Sessions => &copy.sessions.description,
            Self::Ci => &copy.ci.description,
            Self::Assistants => &copy.assistants.description,
        }
    }
}

/// One row of the section (`rowCases`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceTeamsRow {
    pub id: DeviceTeamsRowId,
    pub disabled: bool,
    /// Replaces the row's description while disabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// `assistants`: the team ids it may pick (the others list every team).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
}

/// The pickers' team order: name (case-insensitive), then id (`orderCases`).
pub fn device_team_order<T: Clone>(teams: &[T], key: impl Fn(&T) -> (&str, &str)) -> Vec<T> {
    let mut out = teams.to_vec();
    out.sort_by(|a, b| {
        let (a_id, a_name) = key(a);
        let (b_id, b_name) = key(b);
        a_name.to_lowercase().cmp(&b_name.to_lowercase()).then_with(|| a_id.cmp(b_id))
    });
    out
}

/// The section's rows, in order. `assistants_disabled` = member-space
/// `optInRow`'s detail when disabled, else None; `team_ids` = the viewer's
/// team ids in picker order (None = `shared_team_ids` as is).
pub fn device_team_rows(
    kind: Option<&str>,
    platform: Option<&str>,
    shared_team_ids: &[String],
    assistants_disabled: Option<&str>,
    team_ids: Option<&[String]>,
) -> Vec<DeviceTeamsRow> {
    let mut rows = vec![DeviceTeamsRow { id: DeviceTeamsRowId::Sessions, disabled: false, description: None, options: None }];
    rows.push(if runner_unsupported(kind, platform) {
        DeviceTeamsRow {
            id: DeviceTeamsRowId::Ci,
            disabled: true,
            description: Some(runner_copy("notice.unsupported.title").to_string()),
            options: None,
        }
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

/// What a picker change asks before its write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DeviceTeamsConfirm {
    /// device-sandbox.json `copy.share*` ({team} = the first added team).
    Share { team: String },
    /// prompts.json `unshare-device` ({team} = the removed teams' label).
    Unshare { team: String },
    /// member-space.json `copy.optIn*`.
    OptIn,
}

/// `confirmCases`: what a change asks before its write, in order (removal
/// first; `ci` never asks). `teams` = the picker's teams (their order).
pub fn device_teams_confirm(
    row: DeviceTeamsRowId,
    prev: &[String],
    next: &[String],
    shared_team_ids: &[String],
    sandbox: bool,
    teams: &[ScopeTeam],
) -> Vec<DeviceTeamsConfirm> {
    let added: Vec<String> = next.iter().filter(|id| !prev.contains(id)).cloned().collect();
    let removed: Vec<String> = prev.iter().filter(|id| !next.contains(id)).cloned().collect();
    let mut asks = Vec::new();
    match row {
        DeviceTeamsRowId::Sessions => {
            if !removed.is_empty() {
                asks.push(DeviceTeamsConfirm::Unshare { team: scope_device_label(teams, &removed) });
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

/// `pickupCases`: whether a session may start on a device, and sandboxed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevicePickup {
    pub allowed: bool,
    pub sandboxed: bool,
}

/// The owner is never restricted on their own device; a teammate only for a
/// team the device is shared with (sandboxed); nobody else.
pub fn device_pickup(owner: bool, team_id: &str, shared_team_ids: &[String]) -> DevicePickup {
    if owner {
        return DevicePickup { allowed: true, sandboxed: false };
    }
    let shared = shared_team_ids.iter().any(|id| id == team_id);
    DevicePickup { allowed: shared, sandboxed: shared }
}

/// `dispatchCases`: whether a device runs team `team_id`'s CI and eCode jobs.
pub fn runner_serves(runner_team_ids: &[String], team_id: &str) -> bool {
    runner_team_ids.iter().any(|id| id == team_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE_JSON).unwrap()
    }

    fn cases<'a>(f: &'a Value, list: &str) -> &'a Vec<Value> {
        let cases = f[list].as_array().unwrap();
        assert!(!cases.is_empty(), "{list} is empty");
        cases
    }

    fn ids(value: &Value) -> Vec<String> {
        serde_json::from_value(value.clone()).unwrap()
    }

    fn world(f: &Value) -> Vec<ScopeTeam> {
        serde_json::from_value(f["world"]["teams"].clone()).unwrap()
    }

    #[test]
    fn copy_and_test_ids_are_the_fixtures() {
        let f = fixture();
        let copy = &DEVICE_SHARING.copy;
        assert_eq!(copy.section, f["copy"]["section"].as_str().unwrap());
        assert_eq!(copy.sessions.label, f["copy"]["sessions"]["label"].as_str().unwrap());
        assert_eq!(copy.sessions.description, f["copy"]["sessions"]["description"].as_str().unwrap());
        assert_eq!(copy.ci.label, f["copy"]["ci"]["label"].as_str().unwrap());
        assert_eq!(copy.ci.description, f["copy"]["ci"]["description"].as_str().unwrap());
        assert_eq!(copy.assistants.description, f["copy"]["assistants"]["description"].as_str().unwrap());
        assert_eq!(copy.no_teams, f["copy"]["noTeams"].as_str().unwrap());
        assert_eq!(DEVICE_SHARING.test_ids.section, f["testIds"]["section"].as_str().unwrap());
        for row in [DeviceTeamsRowId::Sessions, DeviceTeamsRowId::Ci, DeviceTeamsRowId::Assistants] {
            let key = json!(row).as_str().unwrap().to_string();
            assert_eq!(row.test_id(), f["testIds"][&key].as_str().unwrap());
        }
        assert_eq!(DeviceTeamsRowId::Assistants.label(), "Members' Assistants");
        assert_eq!(DeviceTeamsRowId::Ci.description(), copy.ci.description);
    }

    #[test]
    fn section_cases() {
        let f = fixture();
        for case in cases(&f, "sectionCases") {
            let got = device_teams_section(case["mine"].as_bool().unwrap(), case["teams"].as_u64().unwrap() as usize);
            assert_eq!(json!(got), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn row_cases() {
        let f = fixture();
        for case in cases(&f, "rowCases") {
            let input = &case["input"];
            let got = device_team_rows(
                input["kind"].as_str(),
                input["platform"].as_str(),
                &ids(&input["sharedTeamIds"]),
                input["assistantsDisabled"].as_str(),
                None,
            );
            assert_eq!(json!(got), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn the_assistants_options_follow_the_viewers_team_order() {
        let shared = vec!["t3".to_string(), "t1".to_string()];
        let order = vec!["t1".to_string(), "t2".to_string(), "t3".to_string()];
        let rows = device_team_rows(Some("server"), Some("linux"), &shared, None, Some(&order));
        assert_eq!(rows[2].options.as_deref(), Some(&["t1".to_string(), "t3".to_string()][..]));
    }

    #[test]
    fn confirm_cases() {
        let f = fixture();
        let teams = world(&f);
        for case in cases(&f, "confirmCases") {
            let input = &case["input"];
            let row: DeviceTeamsRowId = serde_json::from_value(input["row"].clone()).unwrap();
            let got = device_teams_confirm(
                row,
                &ids(&input["prev"]),
                &ids(&input["next"]),
                &ids(&input["sharedTeamIds"]),
                input["sandbox"].as_bool().unwrap(),
                &teams,
            );
            assert_eq!(json!(got), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn pickup_cases() {
        let f = fixture();
        for case in cases(&f, "pickupCases") {
            let input = &case["input"];
            let got = device_pickup(input["owner"].as_bool().unwrap(), input["teamId"].as_str().unwrap(), &ids(&input["sharedTeamIds"]));
            assert_eq!(json!(got), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn dispatch_cases() {
        let f = fixture();
        for case in cases(&f, "dispatchCases") {
            let input = &case["input"];
            let got = runner_serves(&ids(&input["runnerTeamIds"]), input["teamId"].as_str().unwrap());
            assert_eq!(json!(got), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn order_cases() {
        let f = fixture();
        for case in cases(&f, "orderCases") {
            let teams: Vec<ScopeTeam> = serde_json::from_value(case["teams"].clone()).unwrap();
            let got: Vec<String> =
                device_team_order(&teams, |t| (t.id.as_str(), t.name.as_str())).into_iter().map(|t| t.id).collect();
            assert_eq!(json!(got), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn the_cli_tools_are_listed() {
        let f = fixture();
        assert_eq!(f["tools"], json!(["devices_list", "devices_share", "devices_unshare"]));
    }
}
