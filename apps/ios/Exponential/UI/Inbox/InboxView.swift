import ExpCore
import ExpUI
import SwiftUI

/// Linear-style single activity stream: one row per issue group — a widget
/// reporter's reply (`reporter_reply`, SLOP-4) is issue-scoped and rides its
/// issue's row like `issue_comment` — showing the latest notification's
/// sentence (titles are already full human sentences — no composition), a
/// circular type-icon badge leading, relative time + an unread dot trailing.
/// Fully-read groups render dimmed. Tapping a row marks its group read and
/// opens the issue. Open-PR review triage moved to the web/desktop Reviews
/// surfaces.
///
/// EXP-58: no background or navigation chrome of its own — it renders
/// embedded as the My Work tab's Inbox segment; MyWorkView owns the view
/// model (segment control needs the unread count) and its observation
/// lifecycle.
struct InboxListContent: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute
    @Environment(SessionListsModel.self) private var lists
    @Environment(\.accountScopes) private var scopes
    let viewModel: InboxViewModel
    /// #EXP-2782: the other signed-in servers' inboxes, whose rows follow
    /// this account's (every server together; a row opens in its own account).
    var others: [InboxViewModel] = []
    /// #EXP-2782: another server's block inside the list: its name over its
    /// rows, nothing while it has none.
    var embedded = false

    /// The clock the waiting rows' ages read.
    @State private var now = Date()

    var body: some View {
        if embedded {
            if !viewModel.entries.isEmpty {
                VStack(spacing: 0) {
                    ServerSectionHeader(accountId: accountId)
                    rows
                }
            }
        } else {
            page
                .task {
                    while !Task.isCancelled {
                        try? await Task.sleep(for: .seconds(60))
                        now = Date()
                    }
                }
        }
    }

    /// #EXP-2974 (inbox-route.json NEEDS YOU FIRST): THE Needs you list's own
    /// rows, every signed-in server's together, each with its account.
    private var waiting: [AllAccounts.Tagged<NeedsYou.Row>] {
        AllAccounts.needsYou(
            ([(accountId, lists)] + (scopes?.others ?? []).map { ($0.accountId, $0.sessionLists) }).map { id, lists in
                AllAccounts.Tagged(
                    accountId: id, value: lists.needsYou(me: deps.auth.userId(forAccountId: id), now: now)
                )
            }
        )
    }

    @ViewBuilder
    private var page: some View {
        let waiting = waiting
        // The phones' inbox lists every team, so no row's team decides.
        let section = InboxRoute.inboxNeedsYou(waiting.map { InboxRoute.Waiting.Input($0.value, teamId: nil) }, teamId: nil)
        let loading = viewModel.entries.isEmpty && !viewModel.notificationsSynced
        if section == nil, loading {
            // EXP-1275 (D8): the first load is skeleton rows.
            SkeletonRows()
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        } else if section == nil, others.isEmpty, viewModel.entries.isEmpty {
            EmptyState(.inbox)
                .frame(maxHeight: .infinity)
        } else {
            ScrollView {
                VStack(spacing: 0) {
                    if let section {
                        needsYouSection(section, waiting: waiting)
                        if !viewModel.entries.isEmpty || others.contains(where: { !$0.entries.isEmpty }) {
                            GlassSectionBand(InboxRoute.Waiting.Copy.updates)
                                .accessibilityElement(children: .contain)
                                .accessibilityIdentifier(InboxRoute.Waiting.TestIds.updates)
                        }
                    }
                    if loading {
                        SkeletonRows()
                    } else {
                        rows
                        ForEach(others, id: \.accountId) { other in
                            InboxListContent(viewModel: other, embedded: true).accountScope(other.accountId)
                        }
                    }
                }
                .padding()
            }
        }
    }

    /// The section: its header with every waiting row's count and View all,
    /// then the newest rows. Nothing is answered here.
    private func needsYouSection(
        _ section: InboxRoute.Waiting.Section, waiting: [AllAccounts.Tagged<NeedsYou.Row>]
    ) -> some View {
        VStack(spacing: 0) {
            GlassSectionBand(InboxRoute.Waiting.Copy.title, count: section.count) {
                EmptyView()
            } trailing: {
                Button {
                    pushRoute(.needsYou(accountId: accountId))
                } label: {
                    HStack(spacing: 4) {
                        Text(InboxRoute.Waiting.Copy.viewAll)
                            .font(.expCaption)
                        AppIcon(AppIcons.uiChevronRight, size: 12)
                    }
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    // A finger's target without a taller band.
                    .padding(12)
                    .contentShape(Rectangle())
                    .padding(-12)
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier(InboxRoute.Waiting.TestIds.viewAll)
            }
            ForEach(section.rows) { row in
                Button {
                    guard let source = waiting.first(where: { $0.value.messageId == row.messageId }) else { return }
                    Task { pushRoute(await AppRoute.openingNeedsYou(source.value, accountId: source.accountId, deps: deps)) }
                } label: {
                    waitingRow(row)
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier(InboxRoute.Waiting.TestIds.row)
            }
        }
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(InboxRoute.Waiting.TestIds.section)
    }

    /// The inbox's own row: the icon in the needs-you tone, the muted label
    /// over the title, the age and a chevron.
    private func waitingRow(_ row: InboxRoute.Waiting.Row) -> some View {
        HStack(alignment: .top, spacing: 10) {
            AppIcon(row.icon == Dock.Icons.plan ? AppIcons.codingPlan : AppIcons.uiHelp, size: AppIcon.Size.small)
                .foregroundStyle(DesignTokens.Semantic.yellow)
                .frame(width: 28, height: 28)
                .background(Color.white.opacity(0.08), in: Circle())

            VStack(alignment: .leading, spacing: 3) {
                Text(row.label)
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    .lineLimit(1)
                Text(row.title)
                    .font(.expSubheadline.weight(.medium))
                    .foregroundStyle(.white)
                    .lineLimit(1)
            }

            Spacer(minLength: 8)

            HStack(spacing: 6) {
                Text(row.age)
                    .font(.expCaption2)
                AppIcon(AppIcons.uiChevronRight, size: 12)
            }
            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
            .padding(.top, 3)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .flatRow()
        // The blank between the texts and the age is the row too.
        .contentShape(Rectangle())
    }

    /// The account's rows.
    private var rows: some View {
                // EXP-818: the inbox is a TABLE — flat rows with no gap
                // (`.flatRow()`), the way web's and the IDE's inbox read.
                LazyVStack(spacing: 0) {
                    ForEach(viewModel.entries) { entry in
                        switch entry {
                        case .issue(let group):
                            NavigationLink(value: AppRoute.issue(accountId: accountId, id: group.issue.id)) {
                                streamRow(group)
                            }
                            .buttonStyle(.plain)
                            // EXP-642: the store slide's pop-out rect is
                            // measured off the first row (`PopRects`).
                            .accessibilityIdentifier("notification-row")
                            .simultaneousGesture(TapGesture().onEnded { viewModel.markGroupRead(group) })
                        case .message(let entry):
                            // An agent's message (EXP-801) is the content;
                            // #EXP-1456: one naming a session (an agent's
                            // decision, a mention) opens it.
                            sessionRowButton(entry.target, markRead: { viewModel.markMessageRead(entry) }) {
                                messageRow(entry)
                            }
                        case .blockedRun(let entry):
                            // A blocked session (EXP-980) opens the SESSION. A
                            // row whose session has been pruned has nowhere to
                            // go, so it only marks itself read. #EXP-1534: a
                            // signed-out login opens its device's settings.
                            sessionRowButton(entry.target, markRead: { viewModel.markBlockedRunRead(entry) }) {
                                blockedRunRow(entry)
                            }
                        }
                    }
                }
    }

    /// #EXP-1456 (inbox-route.json): an issue-less row's tap marks it read
    /// first, then opens its session by `InboxRoute.sessionTarget` (the
    /// viewer's own agent conversation = the agent's page, a chat = the
    /// chat, else the session); #EXP-1534: a device target opens the
    /// Devices page with that device's settings open; #VAPP-356: an app
    /// target opens the app on its screen; no target = only mark
    /// read.
    private func sessionRowButton<Label: View>(
        _ target: InboxRoute.RowTarget,
        markRead: @escaping () -> Void,
        @ViewBuilder label: () -> Label
    ) -> some View {
        Button {
            markRead()
            switch target {
            case let .session(sessionId):
                Task { pushRoute(await AppRoute.openingInbox(sessionId, accountId: accountId, deps: deps)) }
            case let .device(deviceRowId):
                deps.deepLinkBus.navigateToDevice(deviceRowId, accountId: accountId)
            case let .app(target):
                deps.deepLinkBus.navigateToApp(target, accountId: accountId)
            case .issue, .none:
                break
            }
        } label: {
            label()
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("notification-row")
    }

    private func streamRow(_ group: InboxViewModel.Group) -> some View {
        let unread = group.unread > 0
        return HStack(alignment: .top, spacing: 10) {
            // Circular type-icon badge (no actor avatar — notifications carry
            // no actor column; the sentence names the actor).
            typeBadge(group.latest?.type)

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    if let identifier = group.issue.identifier {
                        Text(identifier)
                            .font(.expMono(.caption))
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .lineLimit(1)
                    }
                    Text(group.issue.title)
                        .font(.expSubheadline.weight(unread ? .semibold : .regular))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                }
                if let latest = group.latest {
                    Text(latest.title)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                        .lineLimit(1)
                }
            }

            Spacer(minLength: 8)

            HStack(spacing: 6) {
                if let latest = group.latest {
                    Text(relativeDate(latest.createdAt))
                        .font(.expCaption2)
                        .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                }
                if unread {
                    Circle()
                        .fill(DesignTokens.Palette.primary)
                        .frame(width: 8, height: 8)
                }
            }
            .padding(.top, 3)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        // EXP-818: the flat list row — the material card these three rows used
        // to wear is gone (glass is tokens, never a system material).
        .flatRow()
        .contentShape(Rectangle())
        .opacity(unread ? 1 : 0.6)
    }

    /// One agent message row (EXP-801): the bot badge, the sentence
    /// ("Ada's agent: Build finished") as the headline, the team name when
    /// the user is in more than one team, the body underneath.
    private func messageRow(_ entry: InboxViewModel.MessageEntry) -> some View {
        let unread = entry.unread > 0
        let n = entry.notification
        return HStack(alignment: .top, spacing: 10) {
            AppIcon(AppIcons.notificationAgentMessage, size: AppIcon.Size.small)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .frame(width: 28, height: 28)
                .background(Color.white.opacity(0.08), in: Circle())

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(n.title)
                        .font(.expSubheadline.weight(unread ? .semibold : .regular))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                    if let teamName = entry.teamName, viewModel.hasMultipleTeams {
                        Text(teamName)
                            .font(.expCaption)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .lineLimit(1)
                    }
                }
                if let body = n.body, !body.isEmpty {
                    Text(body)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                        .lineLimit(2)
                }
            }

            Spacer(minLength: 8)

            HStack(spacing: 6) {
                Text(relativeDate(n.createdAt))
                    .font(.expCaption2)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                if unread {
                    Circle()
                        .fill(DesignTokens.Palette.primary)
                        .frame(width: 8, height: 8)
                }
            }
            .padding(.top, 3)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        // EXP-818: the flat list row — the material card these three rows used
        // to wear is gone (glass is tokens, never a system material).
        .flatRow()
        .contentShape(Rectangle())
        .opacity(unread ? 1 : 0.6)
    }

    /// One blocked run (EXP-980): the hourglass badge, the sentence
    /// ("EXP-12 hit a rate limit") as the headline, the team name when the
    /// user is in more than one team, the body ("Rate limited · resets in 2h")
    /// underneath. Same anatomy as the agent-message row. #EXP-1534: a
    /// signed-out login is this row too, with its own concept icon.
    private func blockedRunRow(_ entry: InboxViewModel.BlockedRunEntry) -> some View {
        let unread = entry.unread > 0
        let n = entry.notification
        return HStack(alignment: .top, spacing: 10) {
            AppIcon(typeIcon(n.type), size: AppIcon.Size.small)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .frame(width: 28, height: 28)
                .background(Color.white.opacity(0.08), in: Circle())

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(n.title)
                        .font(.expSubheadline.weight(unread ? .semibold : .regular))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                    if let teamName = entry.teamName, viewModel.hasMultipleTeams {
                        Text(teamName)
                            .font(.expCaption)
                            .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                            .lineLimit(1)
                    }
                }
                if let body = n.body, !body.isEmpty {
                    Text(body)
                        .font(.expCaption)
                        .foregroundStyle(.white.opacity(TextOpacity.secondary))
                        .lineLimit(2)
                }
            }

            Spacer(minLength: 8)

            HStack(spacing: 6) {
                Text(relativeDate(n.createdAt))
                    .font(.expCaption2)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                if unread {
                    Circle()
                        .fill(DesignTokens.Palette.primary)
                        .frame(width: 8, height: 8)
                }
            }
            .padding(.top, 3)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        // EXP-818: the flat list row — the material card these rows used to
        // wear is gone (glass is tokens, never a system material).
        .flatRow()
        .contentShape(Rectangle())
        .opacity(unread ? 1 : 0.6)
    }

    /// The badge, wearing the type's label where one is pinned (SLOP-4:
    /// `reporter_reply` reads `ReporterReply.notificationLabel`).
    @ViewBuilder
    private func typeBadge(_ type: String?) -> some View {
        let icon = AppIcon(typeIcon(type), size: AppIcon.Size.small)
            .foregroundStyle(.white.opacity(TextOpacity.secondary))
            .frame(width: 28, height: 28)
            .background(Color.white.opacity(0.08), in: Circle())
        if let label = typeLabel(type) {
            icon.accessibilityLabel(label)
        } else {
            icon
        }
    }

    private func typeLabel(_ type: String?) -> String? {
        type == DomainContract.notificationTypeReporterReply ? ReporterReply.notificationLabel : nil
    }

    /// Locked cross-platform type → shared-registry icon mapping (EXP-273).
    private func typeIcon(_ type: String?) -> String {
        switch type {
        case DomainContract.notificationTypeIssueCreated:
            return AppIcons.notificationIssueCreated
        case DomainContract.notificationTypeIssueAssigned:
            return AppIcons.notificationIssueAssigned
        case DomainContract.notificationTypeIssueComment:
            return AppIcons.notificationIssueComment
        case DomainContract.notificationTypeIssueMention:
            return AppIcons.notificationIssueMention
        case DomainContract.notificationTypeIssueStatusChanged:
            return AppIcons.notificationIssueStatusChanged
        case DomainContract.notificationTypePrOpened:
            return AppIcons.notificationPrOpened
        case DomainContract.notificationTypePrMerged:
            return AppIcons.notificationPrMerged
        case DomainContract.notificationTypeReporterReply:
            return AppIcons.notificationReporterReply
        case DomainContract.notificationTypeAgentMessage:
            return AppIcons.notificationAgentMessage
        case DomainContract.notificationTypeSessionBlocked:
            return AppIcons.notificationSessionBlocked
        case DomainContract.notificationTypeAgentSignedOut:
            return AppIcons.notificationAgentSignedOut
        default:
            return AppIcons.navNotifications
        }
    }

    /// A LIST caption: the compact `just now · 5m · 2h · 3d` ×4 (web
    /// inbox-view, desktop `inbox::relative_time`). `RelativeTime` parses
    /// both Electric wire forms (EXP-169).
    private func relativeDate(_ s: String) -> String {
        RelativeTime.compact(wire: s)
    }

}
