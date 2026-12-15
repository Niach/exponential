//! #EXP-2668: the composer's CONTEXT ROW under the card (team · device ·
//! account), the Rust twin of
//! `packages/domain-contract/src/composer-context-row.ts`, locked by
//! `fixtures/composer-context-row.json` `cases` (the `$comment` holds the
//! rules). Every value is THE genUI Select with the `subtle` trigger; a
//! `read` value is the same Select `readOnly`.

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value;

const COMPOSER_CONTEXT_ROW_JSON: &str =
    include_str!("../../../../../packages/domain-contract/fixtures/composer-context-row.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextRowCopy {
    pub team_title: String,
    pub device_title: String,
    pub account_title: String,
    pub no_device: String,
    pub choose_device: String,
    pub choose_account: String,
    /// #EXP-2772: a session's design system value's title.
    pub design_title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ContextRowTestIds {
    pub row: String,
    pub start: String,
    pub device: String,
    pub account: String,
    /// #EXP-2772: a session's design system value.
    pub design: String,
}

/// `composer-context-row.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextRowSpec {
    pub copy: ContextRowCopy,
    /// The Select's own search threshold (`searchAfter`), restated.
    pub search_from: usize,
    pub test_ids: ContextRowTestIds,
}

pub static COMPOSER_CONTEXT_ROW: LazyLock<ContextRowSpec> = LazyLock::new(|| {
    serde_json::from_str(COMPOSER_CONTEXT_ROW_JSON).expect("composer-context-row.json parses")
});

/// The LEFT value: where the message goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextStart {
    /// THE teams pick (composer-menu.json `teamsPick`, the scope pill).
    Teams,
    /// The agent's team, read-only.
    TeamRead,
}

/// The device value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextDevice {
    /// THE device picker (the next send's machine).
    Pick,
    /// THE session device move.
    Move,
    Read,
}

/// The account value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextAccount {
    /// THE account picker (the next send's login).
    Pick,
    /// THE session account switch.
    Switch,
    Read,
}

/// Which composer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContextSurface {
    /// The New-chat composer.
    #[default]
    Launch,
    /// A chat's composer (an app editor's included).
    Session,
    /// An agent chat's composer.
    Agent,
}

/// The launch composer's recipient (composer-home.json `agentRow`'s pick).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContextRecipient {
    #[default]
    Temporary,
    Assistant,
    Agent,
}

/// TS `ContextRowInput`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContextRowInput {
    pub surface: ContextSurface,
    pub recipient: ContextRecipient,
    /// The viewer is in several teams.
    pub multi_team: bool,
    /// session / agent: composer-menu.json's `assistant` condition.
    pub teams_pick: bool,
    /// session: an app editor's composer.
    pub editor: bool,
    /// session: the session (an editor: its root) is live.
    pub live: bool,
    pub can_steer: bool,
    pub device_online: bool,
    /// #EXP-2746: the picked (launch) or session device is a phone running
    /// its `local` agent: no login, so no account value.
    pub local: bool,
}

/// TS `ContextRow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextRow {
    pub start: Option<ContextStart>,
    pub device: ContextDevice,
    /// `None` = no account value at all (#EXP-2746: a phone's `local`).
    pub account: Option<ContextAccount>,
}

/// TS `contextRow`: the row's three values on `input`.
pub fn context_row(input: &ContextRowInput) -> ContextRow {
    let (start, device, account) = base_context_row(input);
    ContextRow { start, device, account: (!input.local).then_some(account) }
}

fn base_context_row(input: &ContextRowInput) -> (Option<ContextStart>, ContextDevice, ContextAccount) {
    use ContextAccount as A;
    use ContextDevice as D;
    let multi = input.multi_team;
    let steer = input.can_steer && input.device_online;
    if input.surface == ContextSurface::Launch {
        let teams = multi.then_some(ContextStart::Teams);
        return match input.recipient {
            ContextRecipient::Temporary => (teams, D::Pick, A::Pick),
            ContextRecipient::Assistant => (teams, D::Read, A::Read),
            ContextRecipient::Agent => (Some(ContextStart::TeamRead), D::Read, A::Read),
        };
    }
    // #EXP-2763: an existing chat never picks teams (only a NEW chat does).
    let start = None;
    if input.surface == ContextSurface::Agent {
        return (start, D::Read, if steer { A::Switch } else { A::Read });
    }
    if input.editor {
        return if input.live {
            (start, D::Read, A::Switch)
        } else {
            (start, D::Pick, A::Pick)
        };
    }
    let live = input.live && steer;
    (start, if live { D::Move } else { D::Read }, if live { A::Switch } else { A::Read })
}

/// A case's `input` off the fixture's JSON.
pub fn input_from_json(input: &Value) -> ContextRowInput {
    let flag = |key: &str| input[key].as_bool() == Some(true);
    ContextRowInput {
        surface: match input["surface"].as_str() {
            Some("session") => ContextSurface::Session,
            Some("agent") => ContextSurface::Agent,
            _ => ContextSurface::Launch,
        },
        recipient: match input["recipient"].as_str() {
            Some("assistant") => ContextRecipient::Assistant,
            Some("agent") => ContextRecipient::Agent,
            _ => ContextRecipient::Temporary,
        },
        multi_team: flag("multiTeam"),
        teams_pick: flag("teamsPick"),
        editor: flag("editor"),
        live: flag("live"),
        can_steer: flag("canSteer"),
        device_online: flag("deviceOnline"),
        local: flag("local"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start_id(start: Option<ContextStart>) -> Value {
        match start {
            None => Value::Null,
            Some(ContextStart::Teams) => "teams".into(),
            Some(ContextStart::TeamRead) => "team-read".into(),
        }
    }

    fn device_id(device: ContextDevice) -> &'static str {
        match device {
            ContextDevice::Pick => "pick",
            ContextDevice::Move => "move",
            ContextDevice::Read => "read",
        }
    }

    fn account_id(account: Option<ContextAccount>) -> Value {
        match account {
            None => Value::Null,
            Some(ContextAccount::Pick) => "pick".into(),
            Some(ContextAccount::Switch) => "switch".into(),
            Some(ContextAccount::Read) => "read".into(),
        }
    }

    #[test]
    fn the_spec_parses_from_the_fixture() {
        let spec = &*COMPOSER_CONTEXT_ROW;
        assert_eq!(spec.copy.no_device, "No device");
        assert_eq!(spec.search_from, 8);
        assert_eq!(spec.test_ids.row, "composer-context-row");
        assert_eq!(spec.test_ids.design, "composer-context-design");
        assert_eq!(spec.copy.design_title, "Design system");
    }

    /// Every `cases` entry, and every value the fixture names is one we have.
    #[test]
    fn context_row_cases_match_the_fixture() {
        let fixture: Value = serde_json::from_str(COMPOSER_CONTEXT_ROW_JSON).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let row = context_row(&input_from_json(&case["input"]));
            let expected = &case["expected"];
            let name = &case["name"];
            assert_eq!(start_id(row.start), expected["start"], "{name} start");
            assert_eq!(device_id(row.device), expected["device"], "{name} device");
            assert_eq!(account_id(row.account), expected["account"], "{name} account");
        }
        let values = |key: &str| -> Vec<Value> { fixture["values"][key].as_array().unwrap().clone() };
        assert_eq!(values("start"), [None, Some(ContextStart::Teams), Some(ContextStart::TeamRead)].map(start_id));
        assert_eq!(values("device"), [ContextDevice::Pick, ContextDevice::Move, ContextDevice::Read].map(|d| Value::from(device_id(d))));
        assert_eq!(values("account"), [Some(ContextAccount::Pick), Some(ContextAccount::Switch), Some(ContextAccount::Read), None].map(account_id));
    }
}
