import ExpCore
import ExpUI
import SwiftUI

/// #EXP-1715 (composer-menu.json `teamsPick`): the viewer's Assistant's (and
/// #EXP-2122 a plain chat's) Teams pick, which teams a turn may touch,
/// made in THE scope pill (#EXP-2263, `ComposerScopePill`); nothing picked =
/// every team (nil). #EXP-2321: the pill is the ONE place the pick shows (no
/// chip row); its multi sheet stays open while toggling (`multiPick`).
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
    /// #EXP-2321: the `Only this team` shortcut's team (the Assistant's =
    /// the screen's team, a plain root's = its own); nil = disabled.
    let current: String?

    /// The Assistant's (and Home's) pick: every send carries it.
    init(
        owner: ComposerMenu.TeamPickOwner, teams: [ComposerMenu.PickTeam], picked: [String]?,
        current: String? = nil, onChange: @escaping ([String]?) -> Void
    ) {
        self.owner = owner
        self.current = current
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
        current = own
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

/// #EXP-2263 (composer-menu.json `teamsPick.scopePill`): THE scope pill,
/// #EXP-2668 the context row's `start` under the card (composer-context-row.json,
/// the subtle trigger: `inContextRow`), opening THE ScopePicker
/// (scope-picker.json, mode `team`, surface `chat`). Home's plain chat = a
/// SINGLE pick (its primary team); an existing plain root = checkboxes with
/// its own team always checked; the Assistant = checkboxes, nil = every
/// team. Only with more than one team.
struct ComposerScopePill: View {
    let binding: ComposerTeamsBinding
    /// The resolved default (Home), whose reason captions the sheet.
    var resolved: ScopePicker.Default?
    /// #EXP-2275: counts the live cues that moved the pick (Home).
    var flash = 0
    var flashUntil: Date?
    var disabled = false
    /// #EXP-2668: the context row's subtle trigger and its 44pt hit box's
    /// `open`; nil = the ScopePicker's own.
    var triggerVariant: String?
    var open: Binding<Bool>?

    /// The pill as the context row's `start`.
    func inContextRow(open: Binding<Bool>) -> ComposerScopePill {
        var pill = self
        pill.triggerVariant = "subtle"
        pill.open = open
        return pill
    }

    private var single: Bool { binding.owner == .home }

    /// A plain root's own team always stays checked.
    private var lockedTeamId: String? {
        if case let .root(own) = binding.owner { return own }
        return nil
    }

    private var world: ScopePicker.World {
        ScopePicker.World(teams: binding.teams.map { ScopePicker.Team(id: $0.id, name: $0.name) }, boards: [])
    }

    private var value: ScopePicker.Value {
        if single { return ScopePicker.Value(teamId: binding.picked?.first) }
        return ScopePicker.Value(teamIds: binding.picked)
    }

    /// The reason shows while the pick is still the default.
    private var reason: String? {
        guard single, let resolved, resolved.teamId == value.teamId else { return nil }
        return resolved.reason
    }

    var body: some View {
        if binding.teams.count > 1 {
            ScopePickerControl(
                world: world,
                mode: .team,
                multi: !single,
                value: value,
                reason: reason,
                teamIcons: Dictionary(
                    binding.teams.compactMap { team in team.iconUrl.map { (team.id, $0) } },
                    uniquingKeysWith: { first, _ in first }
                ),
                lockedTeamId: lockedTeamId,
                currentTeamId: single ? nil : binding.current,
                disabled: disabled,
                flash: single ? flash : 0,
                flashUntil: single ? flashUntil : nil,
                open: open,
                triggerVariant: triggerVariant
            ) { picked in
                if single {
                    if let teamId = picked.teamId { binding.onChange([teamId]) }
                } else {
                    binding.onChange(picked.teamIds)
                }
            }
        }
    }
}
