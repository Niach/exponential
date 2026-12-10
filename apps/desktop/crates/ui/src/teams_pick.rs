//! #EXP-1715 (composer-menu.json `teamsPick`): the Assistant's TEAMS pick,
//! which teams a turn may touch (`sessions.send` `scopeTeamIds`), and a plain
//! root's; `None` = every team. #EXP-2249: it is made in THE scope pill of
//! the composer's controls row ([`crate::scope_pill`]), over the viewer's
//! teams in the switcher's order. #EXP-2321 (scope-picker.json `multiPick`):
//! the pill is the ONE place the pick shows (no chip row); its picker stays
//! open while rows toggle, with All teams / Only this team over the rows.

use std::rc::Rc;

use gpui::{App, Window};

/// `teamsPick.copy.all`.
#[cfg(test)]
pub(crate) const COPY_ALL: &str = "All teams";
/// `teamsPick.copy.many` (`{n}` = the count).
#[cfg(test)]
pub(crate) const COPY_MANY: &str = "{n} teams";

/// One team the pick lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickTeam {
    pub(crate) id: String,
    pub(crate) name: String,
}

/// The stored pick: `None` = every team.
pub(crate) type TeamsPick = Option<Vec<String>>;

/// THE scope pill over a multi pick (the Assistant's, a plain root's):
/// checkboxes; `None` with a single team. `current` = `Only this team`'s
/// team (a plain root's own; `None` = the window's, the Assistant's),
/// `locked` = the team that never unchecks (a plain root's own).
pub(crate) fn multi_pill(
    id: &'static str,
    picked: TeamsPick,
    current: Option<String>,
    locked: Option<String>,
    disabled: bool,
    on_change: OnTeamsPick,
    cx: &App,
) -> Option<crate::scope_pill::ScopePill> {
    let teams = crate::scope_pill::world(None, cx).teams;
    if teams.len() < 2 {
        return None;
    }
    let value = domain::scope_picker::ScopeValue { team_ids: picked.clone(), ..Default::default() };
    let on_set = on_change.clone();
    let lock = locked.clone();
    Some(crate::scope_pill::ScopePill {
        id: id.into(),
        surface: crate::scope_pill::Surface::Chat,
        multi: true,
        value,
        resolved: None,
        only: None,
        disabled,
        flash: 0,
        host: None,
        subtle: false,
        multi_pick: Some(crate::scope_pill::MultiPick { current, locked, on_set: Rc::new(move |next, window, cx| on_set(next, window, cx)) }),
        on_pick: Rc::new(move |team, window, cx| {
            let next = domain::scope_picker::scope_multi_toggle(&teams, picked.as_deref(), &team, lock.as_deref());
            if next != picked {
                on_change(next, window, cx);
            }
        }),
    })
}

/// A changed pick handed back to the composer.
pub(crate) type OnTeamsPick = Rc<dyn Fn(TeamsPick, &mut Window, &mut App)>;

/// The viewer's teams in the switcher's order (`teams_sorted`; a personal
/// team never syncs).
pub(crate) fn pick_teams(cx: &App) -> Vec<PickTeam> {
    sync::Store::try_global(cx)
        .map(|store| {
            store
                .collections()
                .teams_sorted(cx)
                .into_iter()
                .map(|team| PickTeam { id: team.id, name: team.name })
                .collect()
        })
        .unwrap_or_default()
}

/// The `teams` condition: the viewer belongs to more than one team.
pub(crate) fn several_teams(cx: &App) -> bool {
    sync::Store::try_global(cx).is_some_and(|store| store.collections().teams.read(cx).iter().nth(1).is_some())
}

/// The `assistant` condition: `agent` is the viewer's own Assistant.
pub(crate) fn is_my_assistant(agent: &domain::rows::AgentDefRow, cx: &App) -> bool {
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    agent.is_assistant() && me.is_some() && agent.owner_id == me
}

/// #EXP-2122 (`plainCases`, TS `plainTeamsPick`): a plain root's pick: its
/// own team always, the others from the composer's `picked` (`None` =
/// untouched: the stored ones). `scope` = the next send's `scopeTeamIds`
/// (`None` = left out, `Some(None)` = its own team only).
pub(crate) struct PlainTeamsPick {
    pub shown: Vec<String>,
    pub scope: Option<Option<Vec<String>>>,
}

pub(crate) fn plain_teams_pick(own: &str, stored: Option<&[String]>, picked: Option<&[String]>, teams: &[PickTeam]) -> PlainTeamsPick {
    let ordered = |ids: &[String]| -> Vec<String> {
        teams.iter().filter(|team| team.id != own && ids.contains(&team.id)).map(|team| team.id.clone()).collect()
    };
    let stored = ordered(stored.unwrap_or_default());
    let others = picked.map_or_else(|| stored.clone(), ordered);
    PlainTeamsPick {
        shown: teams.iter().filter(|team| team.id == own || others.contains(&team.id)).map(|team| team.id.clone()).collect(),
        scope: (others != stored).then(|| (!others.is_empty()).then_some(others)),
    }
}

/// A plain root's changed pick (`None` = every team) as its `picked`.
pub(crate) fn plain_others(own: &str, next: TeamsPick, teams: &[PickTeam]) -> Vec<String> {
    next.unwrap_or_else(|| teams.iter().map(|team| team.id.clone()).collect()).into_iter().filter(|id| id != own).collect()
}

/// TS `teamsPickValue` (the phones' old row, still in the fixture).
#[cfg(test)]
pub(crate) fn teams_pick_value(picked: Option<&[String]>, teams: &[PickTeam]) -> String {
    let chosen = chosen_teams(picked, teams);
    match chosen.len() {
        0 => COPY_ALL.to_string(),
        n if n == teams.len() => COPY_ALL.to_string(),
        1 => chosen[0].name.clone(),
        n => COPY_MANY.replace("{n}", &n.to_string()),
    }
}

#[cfg(test)]
fn chosen_teams<'a>(picked: Option<&[String]>, teams: &'a [PickTeam]) -> Vec<&'a PickTeam> {
    teams.iter().filter(|team| picked.is_none_or(|picked| picked.contains(&team.id))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/composer-menu.json")).unwrap()
    }

    fn teams_of(value: &serde_json::Value) -> Vec<PickTeam> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|team| PickTeam {
                id: team["id"].as_str().unwrap().into(),
                name: team["name"].as_str().unwrap().into(),
            })
            .collect()
    }

    /// composer-menu.json `teamsPick`: the copy and every `valueCases` entry.
    #[test]
    fn the_teams_pick_replays_the_fixture() {
        let fixture = fixture();
        let pick = &fixture["teamsPick"];
        assert_eq!(pick["copy"]["all"], COPY_ALL);
        assert_eq!(pick["copy"]["many"], COPY_MANY);
        let ids = |value: &serde_json::Value| -> TeamsPick {
            value.as_array().map(|ids| ids.iter().map(|id| id.as_str().unwrap().to_string()).collect())
        };
        let plain = pick["plainCases"].as_array().unwrap();
        assert!(!plain.is_empty());
        for case in plain {
            let got = plain_teams_pick(case["own"].as_str().unwrap(), ids(&case["stored"]).as_deref(), ids(&case["picked"]).as_deref(), &teams_of(&case["teams"]));
            assert_eq!(Some(got.shown), ids(&case["expected"]["shown"]), "{}", case["name"]);
            let scope = &case["expected"]["scope"];
            assert_eq!(got.scope, (scope.as_str() != Some("unchanged")).then(|| ids(scope)), "{}", case["name"]);
        }
        let cases = pick["valueCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let teams = teams_of(&case["teams"]);
            let picked: TeamsPick = case["picked"]
                .as_array()
                .map(|ids| ids.iter().map(|id| id.as_str().unwrap().to_string()).collect());
            assert_eq!(teams_pick_value(picked.as_deref(), &teams), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    /// #EXP-2321: `removableCases` left the fixture with the chip row.
    #[test]
    fn the_chip_row_is_gone() {
        let fixture = fixture();
        assert!(fixture["teamsPick"].get("removableCases").is_none());
        assert!(fixture["teamsPick"]["$comment"].as_str().unwrap().contains("no `TeamPickChips`"));
    }
}
