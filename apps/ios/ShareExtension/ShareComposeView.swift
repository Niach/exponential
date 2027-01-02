import SwiftUI
import UIKit

/// Root SwiftUI surface for the extension: extracts the shared payload, then
/// shows the Share to flow (or a guidance message when not signed in / nothing
/// to share).
struct ShareRootView: View {
    let deps: ShareDependencies
    let extensionItems: [NSExtensionItem]
    /// EXP-1635: the `conversationIdentifier` of a direct share.
    let directShareId: String?
    let onComplete: () -> Void
    let onCancel: () -> Void

    @State private var payload: SharedPayload?
    @State private var loading = true

    var body: some View {
        Group {
            if loading {
                // #EXP-2481: the Share to rows' placeholder, not a spinner.
                VStack(spacing: 0) {
                    SkeletonRows(rows: 3, rowHeight: 52)
                    Spacer(minLength: 0)
                }
                .padding(16)
            } else if let payload {
                ShareFlowView(
                    deps: deps, payload: payload, directShareId: directShareId,
                    onComplete: onComplete, onCancel: onCancel
                )
            } else {
                ShareMessageView(message: "Nothing to share here.", onCancel: onCancel)
            }
        }
        // #EXP-1845: the composer's attachment toasts, the app's stack.
        .toastHost(Toaster.shared)
        .task {
            payload = await ShareItemExtractor.extract(from: extensionItems)
            loading = false
            // #EXP-3045: named before anything is made of the share.
            if let payload { Toaster.shared.refused(payload.refusals) }
        }
    }
}

/// EXP-1635 (share-targets.json): step 1 under one navigation stack, with
/// step 2 pushed over it (Back returns to Share to). A direct share opens with
/// step 2 already pushed; an id the viewer no longer sees stays on step 1.
struct ShareFlowView: View {
    let deps: ShareDependencies
    let payload: SharedPayload
    let onComplete: () -> Void
    let onCancel: () -> Void

    @State private var path: [ShareRoute]
    @State private var teamKey: String?
    /// Retained across Send attempts, like `ShareSubmitter`.
    @State private var submitter: ShareChatSubmitter?
    /// The New issue page's, retained across Create attempts.
    @State private var issueSubmitter: ShareSubmitter?

    private let teams: [ShareTeam]
    private let mirrors: [String: MirroredShareTargets]

    init(
        deps: ShareDependencies,
        payload: SharedPayload,
        directShareId: String?,
        onComplete: @escaping () -> Void,
        onCancel: @escaping () -> Void
    ) {
        self.deps = deps
        self.payload = payload
        self.onComplete = onComplete
        self.onCancel = onCancel
        // Only accounts that still hold a token (see `ShareComposeView`).
        let signedIn = deps.auth.authenticatedAccountIds
        let boards = SharedBoardMirror.readBoards().filter { signedIn.contains($0.accountId) }
        var seen = Set<String>()
        let teams = boards
            .map { ShareTeam(accountId: $0.accountId, teamId: $0.teamId, name: $0.teamName) }
            .filter { seen.insert($0.id).inserted }
        self.teams = teams
        var mirrors: [String: MirroredShareTargets] = [:]
        for accountId in signedIn {
            mirrors[accountId] = SharedShareMirror.read(accountId: accountId)
        }
        self.mirrors = mirrors

        // #EXP-2263: the chats' team = the active account's last share
        // destination's (the share recents), else the first. New issue picks
        // its own (`ShareComposeView`'s Create in group).
        let active = deps.auth.activeAccountId
        let recentTeam = active.flatMap { account in
            ScopeRecents.read(accountId: account, surface: .share).lazy.compactMap { entry in
                teams.first { $0.accountId == account && $0.teamId == entry.teamId }
            }.first
        }
        var team = recentTeam ?? teams.first
        var route: ShareRoute?
        switch directShareId.flatMap(ShareTargets.parseDirectShareId) {
        case let .agent(id)?:
            for (accountId, mirror) in mirrors {
                // #EXP-1714: the viewer's global Assistant has no synced
                // home team: it opens in the account's current team.
                guard let agent = mirror.agents.first(where: { $0.id == id }),
                      AgentOrdering.visibleAgent(agent, me: mirror.userId),
                      let home = teams.first(where: { $0.accountId == accountId && $0.teamId == agent.teamId })
                      ?? (team?.accountId == accountId ? team : nil)
                      ?? teams.first(where: { $0.accountId == accountId }) else { continue }
                team = home
                route = .compose(pick: id)
            }
        case let .chat(id)?:
            for (accountId, mirror) in mirrors {
                guard let chat = mirror.chats.first(where: { $0.id == id }),
                      let home = teams.first(where: { $0.accountId == accountId && $0.teamId == chat.root.teamId }) else { continue }
                team = home
                route = .chat(id: id)
            }
        case nil:
            break
        }
        _teamKey = State(initialValue: team?.id)
        _path = State(initialValue: route.map { [$0] } ?? [])
    }

    private var team: ShareTeam? { teams.first { $0.id == teamKey } }
    private var mirror: MirroredShareTargets? { team.flatMap { mirrors[$0.accountId] } }

    private var agents: [MirroredAgent] {
        guard let team, let mirror else { return [] }
        // #EXP-1714: the viewer's global Assistant (its team never syncs)
        // lists in every team.
        let inTeam = AgentOrdering.agentsInTeam(
            mirror.agents,
            teamId: team.teamId,
            teamIds: teams.filter { $0.accountId == team.accountId }.map(\.teamId),
            me: mirror.userId
        )
        return ShareTargets.shareTargets(agents: inTeam, me: mirror.userId).agents
    }

    var body: some View {
        // Any signed-in account can receive a share (the same rule the app's
        // nav gate uses); the ACTIVE account is routinely tokenless after a
        // per-server sign-out and says nothing about the others.
        if !deps.auth.hasAuthenticatedAccount {
            ShareMessageView(
                message: "Sign in to Exponential first, then try sharing again.",
                onCancel: onCancel
            )
        } else if teams.isEmpty {
            ShareMessageView(
                message: "Open Exponential and let it sync once, then try sharing again.",
                onCancel: onCancel
            )
        } else {
            NavigationStack(path: $path) {
                ShareToPage(teams: teams, teamKey: $teamKey, agents: agents, images: payload.images)
                    .navigationTitle(ShareTargets.Copy.title)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Cancel", action: cancel)
                        }
                    }
                    .navigationDestination(for: ShareRoute.self, destination: page)
            }
        }
    }

    private func cancel() {
        guard let issueSubmitter else { return onCancel() }
        Task {
            await issueSubmitter.cancel()
            onCancel()
        }
    }

    @ViewBuilder
    private func page(_ route: ShareRoute) -> some View {
        switch route {
        case .newIssue:
            // #EXP-2263: its own Create in group, never the team above.
            issuePage
        case let .compose(pick):
            composer(pick: pick, chat: nil)
        case let .chat(id):
            composer(pick: ComposerAgentRow.temporaryPick, chat: mirror?.chats.first { $0.id == id })
        }
    }

    /// #EXP-2263: the New issue page over every signed-in account's boards.
    @ViewBuilder
    private var issuePage: some View {
        let signedIn = deps.auth.authenticatedAccountIds
        let boards = SharedBoardMirror.readBoards().filter { signedIn.contains($0.accountId) }
        if boards.isEmpty {
            ShareMessageView(
                message: "Open Exponential and let it sync once, then try sharing again.",
                onCancel: onCancel,
                embedded: true
            )
        } else {
            ShareComposeView(
                scope: ShareScope(boards: boards, activeAccountId: deps.auth.activeAccountId) { account in
                    ScopeRecents.read(accountId: account, surface: .share)
                },
                payload: payload,
                onSubmit: { board, title, description, attachments in
                    // Retained so a retry resumes instead of duplicating.
                    let submitter = issueSubmitter ?? ShareSubmitter(deps: deps)
                    issueSubmitter = submitter
                    return try await submitter.submit(
                        title: title, description: description, attachments: attachments,
                        accountId: board.accountId, teamId: board.teamId, boardId: board.boardId
                    )
                },
                onComplete: onComplete
            )
        }
    }

    private func composer(pick: String, chat: MirroredChat?) -> some View {
        ShareChatComposerPage(
            context: ShareComposerContext(
                teamId: team?.teamId,
                agents: agents,
                me: mirror?.userId,
                devices: team.flatMap { mirror?.startDevices(teamId: $0.teamId) } ?? [],
                chat: chat
            ),
            pick: pick,
            payload: payload,
            onSend: { destination, text, attachments in
                guard let accountId = team?.accountId else { return }
                let submitter = submitter ?? ShareChatSubmitter(deps: deps)
                self.submitter = submitter
                try await submitter.send(
                    accountId: accountId, destination: destination, text: text, attachments: attachments
                )
            },
            onComplete: onComplete
        )
    }
}

/// Simple centered message with a single Cancel action (not-signed-in / empty).
struct ShareMessageView: View {
    let message: String
    let onCancel: () -> Void
    /// Pushed inside the flow's stack: no stack of its own.
    var embedded = false

    var body: some View {
        if embedded {
            page
        } else {
            NavigationStack {
                page
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Cancel", action: onCancel)
                        }
                    }
            }
        }
    }

    private var page: some View {
        VStack(spacing: 16) {
            Image(systemName: "tray")
                .font(.expLargeTitle)
                .foregroundStyle(.secondary)
            Text(message)
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
                .padding(.horizontal, 32)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .navigationTitle("Exponential")
        .navigationBarTitleDisplayMode(.inline)
    }
}
