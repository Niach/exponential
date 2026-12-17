import ExpCore
import ExpUI
import SwiftUI

// #EXP-2109 (sidebar-tree.json `phone`): THE TEAMS TAB, the sidebar's nested
// tree on one page (`TeamTreeList`).

/// #EXP-2277: which team setup flow the Teams page opens.
private struct TeamSetupStart: Identifiable {
    let entry: TeamSetup.Entry
    let id = UUID()
}

/// TEAMS: every member team's tree in one group; the header's + opens
/// `teamsMenu`. #EXP-2782: with several servers signed in, every other
/// server's teams follow as the same tree under its server's name, and a row
/// opens in that server's account (no switch).
struct TeamsView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(TeamState.self) private var teamState
    @Environment(SessionListsModel.self) private var lists
    @Environment(SidebarTreeModel.self) private var tree
    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.accountScopes) private var scopes
    @State private var menuOpen = false
    /// #EXP-2277: the team setup flow the menu or the empty state picked.
    @State private var setupPending: TeamSetup.Entry?
    @State private var teamSetup: TeamSetupStart?
    @State private var showCreateBoard = false
    @State private var gettingStarted = GettingStartedProgress()

    /// The other signed-in servers that hold a team.
    private var otherServers: [AccountModels] {
        (scopes?.others ?? []).filter { $0.accountId != accountId && !$0.teamState.teams.isEmpty }
    }

    /// `phone.empty`: the only team holds nothing yet.
    private var emptyTeamId: String? {
        SidebarTree.phoneTeamsEmpty(teamState.orderedTeams.map { team in
            (id: team.id, count: tree.items(team.id, teamState: teamState, lists: lists).count)
        })
    }

    var body: some View {
        ZStack {
            AppBackground()
            if !tree.loaded {
                SkeletonRows()
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            } else if teamState.teams.isEmpty, otherServers.isEmpty {
                EmptyState(.noTeam, actionLabel: "Create or join a team") { teamSetup = TeamSetupStart(entry: .newTeam) }
            } else {
                list
            }
        }
        .tabSwitchContent(.teams, ready: tree.loaded)
        .pageHeader(Chats.Copy.Headers.teams) {
            PageHeaderButton(icon: AppIcons.uiAdd, label: SidebarTree.Copy.newTeam, identifier: "teams-add") {
                menuOpen = true
            }
        }
        .sheet(isPresented: $menuOpen, onDismiss: {
            if let entry = setupPending {
                setupPending = nil
                teamSetup = TeamSetupStart(entry: entry)
            }
        }) {
            TeamMenuSheet(
                title: SidebarTree.Copy.teams,
                items: SidebarTree.teamsMenu.map { item in
                    .init(
                        pick: item,
                        label: item == .newTeam ? SidebarTree.Copy.newTeam : SidebarTree.Copy.joinTeam,
                        icon: item == .newTeam ? AppIcons.uiAdd : AppIcons.uiInvite,
                        testId: item.rawValue
                    )
                }
            ) { pick in
                // New team = the newTeam flow; Join = its join step.
                setupPending = pick == .newTeam ? .newTeam : .join
                menuOpen = false
            }
        }
        // Its own node: one presentation per node.
        // #EXP-2277: the SAME full-screen flow as the first sign-up.
        .fullScreenCover(item: $teamSetup) { start in
            TeamSetupFlow(
                model: TeamSetupModel(
                    deps: deps,
                    accountId: accountId,
                    entry: start.entry,
                    sourceTeamId: start.entry == .newTeam ? teamState.orderedTeams.first?.id : nil
                ),
                onClose: { teamSetup = nil }
            ) { teamId in
                teamSetup = nil
                if let teamId { tree.revealTeam = teamId }
            }
            .environment(\.accountId, accountId)
        }
        .background {
            Color.clear.sheet(isPresented: $showCreateBoard) {
                if let emptyTeamId {
                    CreateBoardSheet(accountId: accountId, teamId: emptyTeamId) { boardId in
                        pushRoute(.board(accountId: accountId, id: boardId))
                    }
                }
            }
        }
        .task(id: "\(accountId)/\(emptyTeamId ?? "")") {
            if let emptyTeamId { gettingStarted.bind(accountId: accountId, teamId: emptyTeamId, deps: deps) }
        }
        .onDisappear { gettingStarted.stop() }
        .accessibilityIdentifier("teams-page")
    }

    private var list: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 16) {
                    if !teamState.teams.isEmpty {
                        // #EXP-2230: flat edge-to-edge rows like the Chats list, no group fill.
                        TeamTreeList(teams: teamState.orderedTeams, onOpen: open)
                    }
                    ForEach(otherServers, id: \.accountId) { models in
                        ServerTeamsSection(teams: models.teamState.orderedTeams)
                            .accountScope(models.accountId)
                    }
                    if let emptyTeamId { empty(emptyTeamId).padding(.horizontal, 16) }
                }
                .padding(.top, 8)
                .padding(.bottom, 16)
            }
            // A link to a team: unfolded and scrolled to, once.
            .onChange(of: tree.revealTeam, initial: true) { _, teamId in
                guard let teamId else { return }
                tree.revealTeam = nil
                tree.setTeamOpen(teamId, true)
                proxy.scrollTo(teamId, anchor: .top)
            }
        }
    }

    private func open(_ row: SidebarTree.PhoneRow) {
        if let route = Self.route(row, accountId: accountId, tree: tree) { pushRoute(route) }
    }

    /// A leaf's page, in the account the tree shows.
    @MainActor static func route(_ row: SidebarTree.PhoneRow, accountId: String, tree: SidebarTreeModel) -> AppRoute? {
        switch row.kind {
        case .team, .folder: nil
        case .item(.board): .board(accountId: accountId, id: row.id)
        case .item(.agent): .agentChannel(accountId: accountId, agentId: row.id)
        case .item(.app): .appRun(accountId: accountId, appId: row.id)
        case .item(.repository):
            .repo(accountId: accountId, teamId: row.teamId, repositoryId: row.id, isOwner: tree.isOwner(row.teamId))
        case .item(.designSystem): .designSystem(accountId: accountId, teamId: row.teamId, id: row.id)
        case .item(.session): .chat(accountId: accountId, chatId: row.id)
        }
    }

    /// The shared empty state over Getting started.
    private func empty(_ teamId: String) -> some View {
        let owner = tree.isOwner(teamId)
        return VStack(spacing: 24) {
            if owner {
                EmptyState(.boards) { showCreateBoard = true }
            } else {
                EmptyState(title: EmptyStateCopy.State.boards.title, icon: AppIcons.navBoards)
            }
            GettingStartedList(
                progress: gettingStarted,
                accountId: accountId,
                teamId: teamId,
                onCreateBoard: owner ? { showCreateBoard = true } : nil
            )
        }
        .padding(.bottom, 24)
    }
}

/// #EXP-2782: another signed-in server's teams on the Teams page: its name,
/// then the same tree, every row opening in that server's account (the view
/// sits in `accountScope`).
struct ServerTeamsSection: View {
    let teams: [TeamEntity]
    /// The iPad sidebar's density.
    var compact = false
    @Environment(SidebarTreeModel.self) private var tree
    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute

    var body: some View {
        VStack(spacing: 0) {
            ServerSectionHeader(accountId: accountId)
                .padding(.horizontal, compact ? 8 : 16)
            TeamTreeList(teams: teams, compact: compact) { row in
                if let route = TeamsView.route(row, accountId: accountId, tree: tree) { pushRoute(route) }
            }
        }
    }
}
