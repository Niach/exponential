import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2122 (composer-menu.json `teamsPick`): a plain chat's Teams pick,
/// which teams a turn may touch. #EXP-2763: an existing chat no longer picks
/// (no scope pill); its stored pick still rides every send. #EXP-2782: the
/// Assistant has NO teams pick (always every team, no `scopeTeamIds`).
struct ComposerTeamsBinding {
    /// The viewer's teams, in `ComposerMenu.pickTeams` order.
    let teams: [ComposerMenu.PickTeam]
    /// nil = every team.
    let picked: [String]?
    let onChange: ([String]?) -> Void
    /// The next send's `scopeTeamIds`; nil = left out (#EXP-2122: a plain
    /// chat's unchanged pick).
    let scope: TeamsScope?
    let owner: ComposerMenu.TeamPickOwner

    /// Home's new plain chat pick: every send carries it.
    init(
        owner: ComposerMenu.TeamPickOwner, teams: [ComposerMenu.PickTeam], picked: [String]?,
        onChange: @escaping ([String]?) -> Void
    ) {
        self.owner = owner
        self.teams = teams
        self.picked = picked
        self.onChange = onChange
        scope = TeamsScope(picked)
    }

    /// #EXP-2122 (`plainTeamsPick`): a plain chat's pick for `root`, its own
    /// team always in it; `onPick` takes the other teams. nil = not the
    /// viewer's plain root (an agent's, an app's, a child, another member's).
    init?(
        root: SessionEntity?, me: String?, draft: AgentSettings.TeamsPickDraft, teams: [ComposerMenu.PickTeam],
        onPick: @escaping ([String]) -> Void
    ) {
        guard let root, root.parentId == nil, root.agentId?.isEmpty ?? true, root.appId?.isEmpty ?? true,
              !root.teamId.isEmpty, root.userId == me, teams.contains(where: { $0.id == root.teamId })
        else { return nil }
        let own = root.teamId
        let pick = ComposerMenu.plainTeamsPick(
            own: own, stored: root.scopeTeamIds, picked: draft.picked(stored: root.scopeTeamIds), teams: teams
        )
        owner = .root(own: own)
        self.teams = teams
        picked = pick.shown
        scope = pick.scope
        // Every team checked again (nil) = each id stored.
        onChange = { next in onPick((next ?? teams.map(\.id)).filter { $0 != own }) }
    }

    /// The viewer's synced teams as pick rows.
    static func teams(_ rows: [TeamEntity]) -> [ComposerMenu.PickTeam] {
        ComposerMenu.pickTeams(rows.map { ComposerMenu.PickTeam(id: $0.id, name: $0.name, iconUrl: $0.iconUrl) })
    }
}
