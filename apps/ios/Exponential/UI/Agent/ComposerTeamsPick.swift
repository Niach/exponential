import ExpCore
import ExpUI
import SwiftUI

/// #EXP-1715 (composer-menu.json `teamsPick`): the viewer's Assistant's (and
/// #EXP-2122 a plain chat's) Teams pick, which teams a turn may touch,
/// made in THE scope pill (#EXP-2263, `ComposerScopePill`); nothing picked =
/// every team (nil). While the pick is a subset of more than one team, the
/// picked teams ride as the composer's removable chips (`TeamsPickChips`).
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

    /// The Assistant's (and Home's) pick: every send carries it.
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

/// #EXP-2263 (composer-menu.json `teamsPick.scopePill`): THE scope pill in
/// the composer's controls row, right of the "+", opening THE ScopePicker
/// (scope-picker.json, mode `team`, surface `chat`). Home's plain chat = a
/// SINGLE pick (its primary team); an existing plain root = checkboxes with
/// its own team always checked; the Assistant = checkboxes, nil = every
/// team. Only with more than one team.
struct ComposerScopePill: View {
    let binding: ComposerTeamsBinding
    /// The chat surface's recents (Home's Suggested).
    var recents: [ScopePicker.Entry] = []
    /// The resolved default (Home), whose reason captions the sheet.
    var resolved: ScopePicker.Default?
    /// #EXP-2275: counts the live cues that moved the pick (Home).
    var flash = 0
    var flashUntil: Date?
    var disabled = false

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
    private var hint: String? {
        guard single, let resolved, let reason = resolved.reason, resolved.teamId == value.teamId else { return nil }
        return ScopePicker.reasonHints[reason] ?? nil
    }

    var body: some View {
        if binding.teams.count > 1 {
            ScopePickerControl(
                world: world,
                mode: .team,
                multi: !single,
                value: value,
                recents: single ? recents : [],
                resolved: single ? resolved : nil,
                hint: hint,
                teamIcons: Dictionary(
                    binding.teams.compactMap { team in team.iconUrl.map { (team.id, $0) } },
                    uniquingKeysWith: { first, _ in first }
                ),
                lockedTeamId: lockedTeamId,
                disabled: disabled,
                flash: single ? flash : 0,
                flashUntil: single ? flashUntil : nil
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

/// The picked teams as the composer's removable chips (a subset only): THE
/// pill chip the prompt subject wears, the team mark + name + ✕.
struct TeamsPickChips: View {
    let binding: ComposerTeamsBinding
    var disabled = false

    var body: some View {
        // #EXP-2263: one picked team = the scope pill's own label, no chip.
        let picked = ComposerMenu.teamsPickChips(binding.picked, teams: binding.teams)
        let chips = picked.count > 1 ? picked : []
        let removable = ComposerMenu.removableTeamChips(owner: binding.owner, chips: chips.map(\.id))
        if !chips.isEmpty {
            FlowLayout(spacing: 8, lineSpacing: 6) {
                ForEach(chips) { team in chip(team, removable: removable.contains(team.id)) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("agent-composer-team-chips")
        }
    }

    private func chip(_ team: ComposerMenu.PickTeam, removable: Bool) -> some View {
        GlassPill(
            team.name,
            mode: .readonly,
            leading: {
                TeamAvatar(iconUrl: team.iconUrl, size: 12)
                    .foregroundStyle(.white)
            },
            trailing: {
                if removable {
                    AppIcon(AppIcons.uiClose, size: 10)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
            }
        )
        .overlay(alignment: .trailing) {
            // A readonly pill takes no hits: the ✕'s 28pt button sits over it.
            if removable {
                Button {
                    binding.onChange(ComposerMenu.removingTeamChip(team.id, picked: binding.picked, teams: binding.teams))
                } label: {
                    Color.clear
                        .frame(width: 28, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(disabled)
                .accessibilityLabel("Remove \(team.name)")
                .accessibilityIdentifier("agent-composer-chip-team-\(team.id)-remove")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("agent-composer-chip-team-\(team.id)")
    }
}
