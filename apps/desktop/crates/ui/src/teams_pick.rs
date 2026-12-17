//! #EXP-2782 (composer-menu.json `teamsPick`, owner 2026-12-15: "NO ACTIVE
//! TEAM"): the Assistant has NO teams pick on any composer (always every
//! team; its sends never carry `scopeTeamIds`), and a plain chat's teams are
//! picked only in the New composer (new-composer.json `teamFilterShown`). What
//! stays here are the conditions the composers ask.

use gpui::App;

/// The `teams` condition: the viewer belongs to more than one team.
pub(crate) fn several_teams(cx: &App) -> bool {
    sync::Store::try_global(cx).is_some_and(|store| store.collections().teams.read(cx).iter().nth(1).is_some())
}

/// The `assistant` condition: `agent` is the viewer's own Assistant.
pub(crate) fn is_my_assistant(agent: &domain::rows::AgentDefRow, cx: &App) -> bool {
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    agent.is_assistant() && me.is_some() && agent.owner_id == me
}

#[cfg(test)]
mod tests {
    fn fixture() -> serde_json::Value {
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/composer-menu.json")).unwrap()
    }

    /// #EXP-2782: the Assistant's teams pick is gone ×4.
    #[test]
    fn the_assistant_has_no_teams_pick() {
        let fixture = fixture();
        let comment = fixture["teamsPick"]["$comment"].as_str().unwrap();
        assert!(comment.contains("#EXP-2782") && comment.contains("the Assistant has NO teams pick"));
    }
}
