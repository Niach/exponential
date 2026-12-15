import ExpCore
import ExpUI
import GRDB
import SwiftUI

// EXP-920 — the entity chips under a settled Exponential tool row, and the
// preview sheet a chip opens. The contract's rule (`EntityPreview`, ExpCore)
// groups the row's `preview.refs` into chips; this file resolves each chip
// against THIS phone's synced rows (GRDB, the run's team) and decides where
// "Open" goes. ×4: web `entity-preview/`, desktop `steer::entity_preview`,
// Android `EntityRefChips`.

/// The chip a tap opened (`.sheet(item:)`).
struct EntityRefTarget: Identifiable {
    let group: EntityPreview.Group
    var id: String { "\(group.ref.kind):\(group.ref.id)" }
}

/// Where a preview's "Open" (or a member row's tap) goes — resolved into a
/// route by the chips view, which owns the navigation seams.
enum EntityNavigation: Equatable {
    case issue(String)
    case board(String)
    case session(String)
    /// NEW-2: one prompt's page (Settings → Prompts); a legacy `action` ref
    /// resolves to the prompt that kept its id.
    case prompt(teamId: String, id: String)
    /// Settings → Prompts (team settings).
    case prompts
    case devices
    /// #EXP-1381: the team settings page of that category; nil = the
    /// team's settings page itself (a team ref, a status — Statuses is a web-only page).
    case teamSettings(TeamSettingsSection?)
    case myWork
}

/// The wrapping chip row: one `EntityChip` per group, a tap opens the
/// preview sheet. Sits under the tool row's caption, indented like the
/// single issue chip did before EXP-920.
struct EntityRefChips: View {
    let refs: [EntityRef]
    let context: AgentIssueRefContext?

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.pushRoute) private var pushRoute
    @Environment(\.chatIssueOutlet) private var chatIssueOutlet
    @State private var target: EntityRefTarget?

    private var groups: [EntityPreview.Group] { EntityPreview.groupRefs(refs) }

    var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(Array(groups.enumerated()), id: \.offset) { _, group in
                EntityRefChip(group: group, context: context) {
                    target = EntityRefTarget(group: group)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .sheet(item: $target) { target in
            EntityRefPreviewSheet(
                group: target.group,
                context: context,
                accountId: accountId,
                onNavigate: { destination in
                    self.target = nil
                    navigate(destination)
                }
            )
        }
    }

    private func navigate(_ destination: EntityNavigation) {
        switch destination {
        case let .issue(id):
            if let context {
                context.onOpen(id)
            } else {
                openIssueInnermost(id, outlet: chatIssueOutlet, deps: deps, accountId: accountId)
            }
        case let .board(id):
            pushRoute(.board(accountId: accountId, id: id))
        case let .session(id):
            pushRoute(.agentSession(accountId: accountId, sessionId: id))
        case let .prompt(teamId, id):
            pushRoute(.prompt(accountId: accountId, teamId: teamId, id: id))
        case .prompts:
            openTeamSettings(.prompts)
        case .devices:
            pushRoute(.devices(accountId: accountId))
        case let .teamSettings(section):
            openTeamSettings(section)
        case .myWork:
            pushRoute(.myWork)
        }
    }

    /// The category's own page of the ref's team; no section = the team's
    /// settings page, no team in context = the Settings tab.
    private func openTeamSettings(_ section: TeamSettingsSection?) {
        if let context, let section {
            pushRoute(.teamSettingsSection(accountId: accountId, teamId: context.teamId, section: section))
        } else if let context {
            pushRoute(.teamSettings(accountId: accountId, teamId: context.teamId))
        } else {
            pushRoute(.settings)
        }
    }
}

/// One chip. An issue that has synced wears its resolved status glyph and
/// the store's title (through the editors' chip memo, so a brand-new issue
/// chips within seconds of arriving); anything else the concept glyph and
/// the contract label.
private struct EntityRefChip: View {
    let group: EntityPreview.Group
    let context: AgentIssueRefContext?
    let onTap: () -> Void

    @Environment(\.accountId) private var accountId

    @MainActor
    private var resolvedIssue: IssueRefLookup.Chip? {
        guard group.ref.kind == "issue", let context,
              let identifier = group.ref.identifier, !identifier.isEmpty
        else { return nil }
        return IssueRefChipCache.chip(
            identifier, scope: context.scope, db: context.db, accountId: accountId
        )
    }

    var body: some View {
        let ref = group.ref
        if let chip = resolvedIssue, let identifier = ref.identifier {
            EntityChip(
                label: EntityPreview.clampChipLabel(identifier),
                detail: EntityPreview.clampChipLabel(chip.title),
                iconName: chip.status.iconName,
                iconColor: chip.status.color,
                bodySize: DesignTokens.Transcript.bodySize,
                onTap: onTap
            )
        } else {
            EntityChip(
                ref: ref,
                bodySize: DesignTokens.Transcript.bodySize,
                onTap: onTap
            )
        }
    }
}

// MARK: - The preview sheet

/// What the sheet paints, resolved once per presentation off the synced rows.
struct EntityPreviewModel {
    enum Icon {
        case glyph(String, Color?)
        case user(UserEntity?, id: String?)
        /// SLOP-4: a person with no `users` row (a widget reporter, a former
        /// member) — the initials chip of the name the card reads, on the
        /// comment's author id when it has one (the hue every client hashes);
        /// nil = the muted grey chip (#EXP-1754).
        case initials(String, hueKey: String?)
        case team(TeamEntity)
        case sessionDot(SessionState, pulsing: Bool)
        case dot(Color)
    }

    struct Fact: Identifiable {
        let id: String
        let label: String
        var icon: String? = nil
        var dot: Color? = nil
        var tint: Color? = nil
    }

    struct Row: Identifiable {
        let id: String
        var icon: Icon? = nil
        let primary: String
        var secondary: String? = nil
        var open: EntityNavigation? = nil
    }

    var icon: Icon
    var eyebrow: String?
    var title: String
    var subtitle: String?
    var excerpt: String?
    var facts: [Fact] = []
    var rows: [Row] = []
    var more: String?
    var open: EntityNavigation?
}

struct EntityRefPreviewSheet: View {
    let group: EntityPreview.Group
    let context: AgentIssueRefContext?
    let accountId: String
    let onNavigate: (EntityNavigation) -> Void
    /// #PERF-5: the resolved card, read off main; nil = the slim card meanwhile.
    @State private var resolved: EntityPreviewModel?

    var body: some View {
        let model = resolved ?? EntityRefResolver.slim(group)
        card(model)
            .task(id: group.ref.id) {
                resolved = await EntityRefResolver.resolve(
                    group: group, teamIds: context?.teamIds ?? [], db: context?.db, accountId: accountId
                )
            }
    }

    private func card(_ model: EntityPreviewModel) -> some View {
        EntityPreviewCard(
            eyebrow: model.eyebrow,
            title: model.title,
            subtitle: model.subtitle,
            excerpt: model.excerpt,
            rows: model.rows.map { row in
                EntityPreviewRow(
                    id: row.id,
                    icon: row.icon.map { AnyView(iconView($0, size: 14)) },
                    primary: row.primary,
                    secondary: row.secondary,
                    onTap: row.open.map { destination in { onNavigate(destination) } }
                )
            },
            more: model.more,
            onOpen: model.open.map { destination in { onNavigate(destination) } },
            icon: { iconView(model.icon, size: 18) },
            facts: {
                ForEach(model.facts) { fact in
                    if let icon = fact.icon {
                        GlassPill(fact.label, icon: icon, dot: fact.dot, tint: fact.tint)
                    } else {
                        GlassPill(fact.label, dot: fact.dot, tint: fact.tint)
                    }
                }
            }
        )
    }

    @ViewBuilder
    private func iconView(_ icon: EntityPreviewModel.Icon, size: CGFloat) -> some View {
        switch icon {
        case let .glyph(name, color):
            AppIcon(name, size: size)
                .foregroundStyle(color ?? .white.opacity(TextOpacity.secondary))
        case let .user(user, id):
            UserAvatar(user: user, id: id, size: size + 6)
        case let .initials(name, hueKey):
            UserAvatar(
                image: nil, initials: memberInitials(forDisplayName: name), hueKey: hueKey, size: size + 6
            )
        case let .team(team):
            TeamAvatar(iconUrl: team.iconUrl, size: size + 6)
        case let .sessionDot(state, pulsing):
            SessionStateDot(state: state, pulsing: pulsing, size: size * 0.6)
        case let .dot(color):
            Circle().fill(color).frame(width: size * 0.6, height: size * 0.6)
        }
    }
}

// MARK: - Resolution

/// One async read per presentation (#PERF-5): the sheet is short-lived, and the
/// rows it lists are a handful. Every branch degrades to the SLIM card — the
/// ref's own label under the kind's glyph — when the row has not synced.
enum EntityRefResolver {
    /// The card before (or without) a read: the ref's own label.
    static func slim(_ group: EntityPreview.Group) -> EntityPreviewModel {
        slimModel(group.ref)
    }

    /// #PERF-5: GRDB's async read, never on main. #EXP-2079 (agent-settings
    /// .json `assistant.chatTeams`): `teamIds` = the chat's teams, in order
    /// (an identifier found in several = the first team's); a status glyph
    /// reads the ISSUE's own team, never the session's.
    static func resolve(
        group: EntityPreview.Group, teamIds: [String], db: DatabaseManager?, accountId: String
    ) async -> EntityPreviewModel {
        let ref = group.ref
        let slim = slimModel(ref)
        guard let db, let pool = try? db.pool(forAccountId: accountId) else { return slim }
        if ref.kind == "list" {
            return await listModel(group, pool: pool, teamIds: teamIds) ?? slim
        }
        // #EXP-2744: a session preview of a child this install does not hold.
        if ref.kind == "session" {
            await SessionChildren.shared.ensure(accountId: accountId, ids: [ref.id])
        }
        let resolved: EntityPreviewModel? = try? await pool.read { db in
            switch ref.kind {
            case "issue": try issueModel(ref, db: db, teamIds: teamIds)
            case "board": try boardModel(ref, db: db)
            case "action", "prompt": try promptModel(ref, db: db)
            case "comment": try commentModel(ref, db: db)
            case "session": try sessionModel(ref, db: db)
            case "label": try labelModel(ref, db: db)
            case "status": try statusModel(ref, db: db)
            case "device": try deviceModel(ref, db: db)
            case "member": try memberModel(ref, db: db, teamIds: teamIds)
            case "team": try teamModel(ref, db: db)
            case "invite": try inviteModel(ref, db: db)
            case "notification": try notificationModel(ref, db: db)
            case "attachment": try attachmentModel(ref, db: db)
            default: nil
            }
        }
        return resolved ?? slim
    }

    /// The card for a ref this phone cannot resolve: the kind's glyph, the
    /// noun as the eyebrow, the chip label as the title. Open only where the
    /// destination is a LIST page that needs no row of its own.
    private static func slimModel(_ ref: EntityRef) -> EntityPreviewModel {
        let glyph = EntityChipIcon.glyph(for: ref)
        let noun = ref.kind == "list"
            ? EntityPreview.kindNoun(ref.id, count: max(0, ref.count ?? 0))
            : EntityPreview.kindNoun(ref.kind)
        return EntityPreviewModel(
            icon: .glyph(glyph, nil),
            eyebrow: ref.kind == "issue" && ref.identifier != nil ? nil : capitalized(noun),
            title: EntityPreview.chipLabel(ref),
            subtitle: EntityPreview.chipDetail(ref),
            open: slimOpen(ref)
        )
    }

    private static func slimOpen(_ ref: EntityRef) -> EntityNavigation? {
        switch ref.kind {
        case "action", "prompt": .prompts
        case "label": .teamSettings(.labels)
        case "member", "invite": .teamSettings(.members)
        case "repository": .teamSettings(.repositories)
        case "status", "team": .teamSettings(nil)
        case "device": .devices
        case "notification": .myWork
        default: nil
        }
    }

    // MARK: Kinds

    /// An identifier in the chat's teams: the first team's in order.
    private static func issue(identifier: String?, teamIds: [String], db: Database) throws -> IssueEntity? {
        guard let identifier else { return nil }
        for teamId in teamIds {
            // #EXP-2767: a previous prefix reads as its board's current one.
            let issue = try IssueRefLookup.aliased(identifier.uppercased(), teamId: teamId, db: db) { ident in
                try IssueEntity.fetchOne(
                    db,
                    sql: """
                    SELECT i.* FROM issues i JOIN boards p ON p.id = i.board_id
                    WHERE upper(i.identifier) = ? AND p.team_id = ?
                    """,
                    arguments: [ident, teamId]
                )
            }
            if let issue { return issue }
        }
        return nil
    }

    private static func issueModel(_ ref: EntityRef, db: Database, teamIds: [String]) throws -> EntityPreviewModel? {
        let found = try IssueEntity.fetchOne(db, key: ref.id)
            ?? issue(identifier: ref.identifier, teamIds: teamIds, db: db)
        guard let issue = found else { return nil }
        let board = try BoardEntity.fetchOne(db, key: issue.boardId)
        let status = try resolvedStatus(issue, db: db)
        var facts: [EntityPreviewModel.Fact] = [
            .init(id: "status", label: status.name, icon: status.iconName, tint: status.color),
        ]
        let priority = IssuePriority(rawValue: issue.priority) ?? .none
        if priority != .none {
            facts.append(.init(id: "priority", label: priority.label, icon: priority.iconName, tint: priority.color))
        }
        let labelIds = try IssueLabelEntity.filter(Column("issue_id") == issue.id).fetchAll(db).map(\.labelId)
        if !labelIds.isEmpty {
            let labels = try LabelEntity.filter(labelIds.contains(Column("id"))).order(Column("name")).fetchAll(db)
            for label in labels {
                facts.append(.init(id: "label:\(label.id)", label: label.name, dot: Color(hex: label.color)))
            }
        }
        var subtitle = board?.name
        if let agentId = issue.assigneeAgentId {
            // #EXP-1383: an agent assignee reads by its name.
            let name = try AgentDefinitionEntity.fetchOne(db, key: agentId)?.name
                ?? AgentSettings.AssigneeCopy.agentFallback
            subtitle = [subtitle, "Assigned to \(name)"].compactMap { $0 }.joined(separator: " · ")
        } else if let assigneeId = issue.assigneeId {
            let assignee = try UserEntity.fetchOne(db, key: assigneeId)
            let name = memberDisplayName(assignee, id: assigneeId)
            subtitle = [subtitle, "Assigned to \(name)"].compactMap { $0 }.joined(separator: " · ")
        }
        return EntityPreviewModel(
            icon: .glyph(status.iconName, status.color),
            eyebrow: issue.identifier ?? "Issue",
            title: issue.title.isEmpty ? "Untitled issue" : issue.title,
            subtitle: subtitle,
            facts: facts,
            open: .issue(issue.id)
        )
    }

    private static func boardModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let board = try BoardEntity.fetchOne(db, key: ref.id) else { return nil }
        let closed = [IssueStatus.done, .cancelled, .duplicate].map(\.rawValue)
        let open = IssueEntity
            .filter(Column("board_id") == board.id)
            .filter(!closed.contains(Column("status")))
        let total = try open.fetchCount(db)
        let issues = try open.order(Column("updated_at").desc).limit(6).fetchAll(db)
        let statuses = try teamStatuses(db: db, teamId: board.teamId)
        let rows = issues.map { issue in
            let status = IssueStatusResolver.resolve(issue, team: statuses)
            return EntityPreviewModel.Row(
                id: issue.id,
                icon: .glyph(status.iconName, status.color),
                primary: issue.title.isEmpty ? "Untitled issue" : issue.title,
                secondary: issue.identifier,
                open: .issue(issue.id)
            )
        }
        return EntityPreviewModel(
            icon: .glyph(BoardTypeDisplay.iconName(for: board), Color(hex: board.color)),
            eyebrow: "Board",
            title: board.name,
            subtitle: "\(board.prefix) · \(total) open \(total == 1 ? "issue" : "issues")",
            rows: rows,
            more: total > rows.count ? "+\(total - rows.count) more" : nil,
            open: .board(board.id)
        )
    }

    /// NEW-2: a prompt (a legacy `action` ref resolves to the prompt that
    /// kept its id): its glyph and name; the body is server-only.
    private static func promptModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let prompt = try PromptEntity.fetchOne(db, key: ref.id) else { return nil }
        return EntityPreviewModel(
            icon: .glyph(ActionIconDisplay.iconName(for: prompt.icon), nil),
            eyebrow: "Prompt",
            title: prompt.name,
            excerpt: nil,
            open: .prompt(teamId: prompt.teamId, id: prompt.id)
        )
    }

    private static func commentModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let comment = try CommentEntity.fetchOne(db, key: ref.id) else { return nil }
        let author = try comment.authorId.flatMap { try UserEntity.fetchOne(db, key: $0) }
        let issue = try IssueEntity.fetchOne(db, key: comment.issueId)
        var rows: [EntityPreviewModel.Row] = []
        if let issue {
            let status = try resolvedStatus(issue, db: db)
            rows.append(.init(
                id: issue.id,
                icon: .glyph(status.iconName, status.color),
                primary: issue.title.isEmpty ? "Untitled issue" : issue.title,
                secondary: issue.identifier,
                open: .issue(issue.id)
            ))
        }
        // SLOP-4: the same caption and name the comment card carries. A
        // reporter's reply reads as the anonymous reporter here (the issue
        // card names the submission's reporter).
        let app = try comment.viaAppId.flatMap { try AppEntity.fetchOne(db, key: $0) }
        let caption = ReporterReply.caption(
            source: comment.source, audience: comment.audience, authorAgentId: comment.authorAgentId,
            viaAppName: app?.deletedAt == nil ? app?.name : nil
        )
        let eyebrow = caption.map { "Comment · \($0)" } ?? "Comment"
        let title: String
        let icon: EntityPreviewModel.Icon
        let agent = try comment.authorAgentId.flatMap { try AgentDefinitionEntity.fetchOne(db, key: $0) }
        if let agent {
            // #EXP-1383: an agent's comment names the AGENT, in its mark.
            let mark = UserAvatarAgent(agent)
            title = agent.name
            icon = .glyph(mark.iconName, mark.tint)
        } else if let override = ReporterReply.authorNameOverride(
            source: comment.source, authorSynced: author != nil, reporterName: nil
        ) {
            title = override
            // #EXP-1754: a former member keys on their id; the reporter
            // (no submission here) has no key = grey, never the shown copy.
            icon = .initials(title, hueKey: avatarHueKey(id: comment.authorId))
        } else {
            title = memberDisplayName(author, id: comment.authorId)
            icon = .user(author, id: comment.authorId)
        }
        return EntityPreviewModel(
            icon: icon,
            eyebrow: eyebrow,
            title: title,
            subtitle: RelativeTime.long(wire: comment.createdAt),
            excerpt: comment.body,
            rows: rows,
            open: .issue(comment.issueId)
        )
    }

    private static func sessionModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let session = try SessionQueries.session(db: db, id: ref.id) else { return nil }
        let state = session.sessionState
        // EXP-1341: ONE display title for a root and a child alike.
        let title = try SessionTree.sessionTitle(db: db, session: session)
        var facts: [EntityPreviewModel.Fact] = [
            // NEW-1: a blocked session names WHY (`blockedKinds`).
            .init(
                id: "state",
                label: SessionTree.sessionKindWord(TreeSession(sessionRow: session), state: state),
                tint: SessionStateDot.color(state)
            ),
        ]
        if let cli = session.cli, !cli.isEmpty {
            facts.append(.init(id: "agent", label: cli.capitalized))
        }
        return EntityPreviewModel(
            icon: .sessionDot(state, pulsing: state == .working),
            eyebrow: "Session",
            title: title,
            subtitle: session.startedAt.map { "Started \(RelativeTime.long(wire: $0))" },
            facts: facts,
            open: .session(session.id)
        )
    }

    private static func labelModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let label = try LabelEntity.fetchOne(db, key: ref.id) else { return nil }
        let color = Color(hex: label.color) ?? .white.opacity(TextOpacity.secondary)
        let count = try IssueLabelEntity.filter(Column("label_id") == label.id).fetchCount(db)
        return EntityPreviewModel(
            icon: .dot(color),
            eyebrow: "Label",
            title: label.name,
            subtitle: "\(count) \(count == 1 ? "issue" : "issues")",
            open: .teamSettings(.labels)
        )
    }

    private static func statusModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let row = try IssueStatusEntity.fetchOne(db, key: ref.id) else { return nil }
        let statuses = try teamStatuses(db: db, teamId: row.teamId)
        let status = IssueStatusResolver.resolve(statusId: row.id, anchor: row.builtinKey, team: statuses)
        return EntityPreviewModel(
            icon: .glyph(status.iconName, status.color),
            eyebrow: "Status",
            title: status.name,
            subtitle: categoryLabel(status.category),
            open: .teamSettings(nil)
        )
    }

    private static func deviceModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let device = try DeviceEntity
            .filter(Column("id") == ref.id || Column("device_id") == ref.id)
            .fetchOne(db)
        else { return nil }
        let online = DeviceLiveness.isOnline(lastSeenAt: device.lastSeenAt)
        return EntityPreviewModel(
            icon: .glyph(DeviceIconDisplay.iconName(for: device), nil),
            eyebrow: "Device",
            title: device.label.isEmpty ? (ref.title ?? "Device") : device.label,
            subtitle: [device.platform, device.version].compactMap { $0 }.joined(separator: " · "),
            facts: [
                online
                    ? .init(id: "online", label: "Online", tint: DesignTokens.Semantic.green)
                    : .init(id: "online", label: "Offline"),
            ],
            open: .devices
        )
    }

    private static func memberModel(_ ref: EntityRef, db: Database, teamIds: [String]) throws -> EntityPreviewModel? {
        let user = try UserEntity.fetchOne(db, key: ref.id)
        // One row per person: the first team's row.
        var membership: TeamMemberEntity?
        for teamId in teamIds where membership == nil {
            membership = try TeamMemberEntity
                .filter(Column("team_id") == teamId && Column("user_id") == ref.id)
                .fetchOne(db)
        }
        guard user != nil || membership != nil else { return nil }
        return EntityPreviewModel(
            icon: .user(user, id: ref.id),
            eyebrow: "Member",
            title: memberDisplayName(user, id: ref.id),
            subtitle: user?.email,
            facts: membership.map { [.init(id: "role", label: $0.role.capitalized)] } ?? [],
            open: .teamSettings(.members)
        )
    }

    private static func teamModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let team = try TeamEntity.fetchOne(db, key: ref.id) else { return nil }
        let members = try TeamMemberEntity.filter(Column("team_id") == team.id).fetchCount(db)
        return EntityPreviewModel(
            icon: .team(team),
            eyebrow: "Team",
            title: team.name,
            subtitle: "\(members) \(members == 1 ? "member" : "members")",
            open: .teamSettings(nil)
        )
    }

    private static func inviteModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let invite = try TeamInviteEntity.fetchOne(db, key: ref.id) else { return nil }
        var facts: [EntityPreviewModel.Fact] = [.init(id: "role", label: invite.role.capitalized)]
        if invite.acceptedAt != nil {
            facts.append(.init(id: "accepted", label: "Accepted", tint: DesignTokens.Semantic.green))
        }
        return EntityPreviewModel(
            icon: .glyph(AppIcons.uiInvite, nil),
            eyebrow: "Invite",
            title: invite.email ?? ref.title ?? "Invite link",
            subtitle: "Expires \(relativeDate(invite.expiresAt))",
            facts: facts,
            open: .teamSettings(.members)
        )
    }

    private static func notificationModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let notification = try NotificationEntity.fetchOne(db, key: ref.id) else { return nil }
        return EntityPreviewModel(
            icon: .glyph(AppIcons.navNotifications, nil),
            eyebrow: "Notification",
            title: notification.title,
            subtitle: RelativeTime.compact(wire: notification.createdAt),
            excerpt: notification.body,
            open: notification.issueId.map { .issue($0) } ?? .myWork
        )
    }

    private static func attachmentModel(_ ref: EntityRef, db: Database) throws -> EntityPreviewModel? {
        guard let attachment = try AttachmentEntity.fetchOne(db, key: ref.id) else { return nil }
        let issue = try IssueEntity.fetchOne(db, key: attachment.issueId)
        var rows: [EntityPreviewModel.Row] = []
        if let issue {
            let status = try resolvedStatus(issue, db: db)
            rows.append(.init(
                id: issue.id,
                icon: .glyph(status.iconName, status.color),
                primary: issue.title.isEmpty ? "Untitled issue" : issue.title,
                secondary: issue.identifier,
                open: .issue(issue.id)
            ))
        }
        return EntityPreviewModel(
            icon: .glyph(AppIcons.uiAttach, nil),
            eyebrow: "Attachment",
            title: attachment.filename,
            subtitle: "\(Int64(attachment.sizeBytes).formatted(.byteCount(style: .file))) · \(attachment.contentType)",
            rows: rows,
            open: .issue(attachment.issueId)
        )
    }

    /// A `list` chip: the chip label as the title, every absorbed member as a
    /// row resolved like a mini chip, and the `+N more` the publisher's count
    /// says lie beyond the refs it sent.
    private static func listModel(
        _ group: EntityPreview.Group, pool: DatabasePool, teamIds: [String]
    ) async -> EntityPreviewModel? {
        let ref = group.ref
        let count = max(0, ref.count ?? 0)
        let rows: [EntityPreviewModel.Row] = (try? await pool.read { db in
            try group.members.map { member in try memberRow(member, db: db, teamIds: teamIds) }
        }) ?? group.members.map { memberRow($0) }
        return EntityPreviewModel(
            icon: .glyph(EntityChipIcon.glyph(for: ref), nil),
            eyebrow: "List",
            title: EntityPreview.chipLabel(ref),
            rows: rows,
            more: count > rows.count ? "+\(count - rows.count) more" : nil
        )
    }

    /// A member row off the store when it is there, else the ref's own label.
    private static func memberRow(_ ref: EntityRef, db: Database, teamIds: [String]) throws -> EntityPreviewModel.Row {
        if ref.kind == "issue" {
            let found = try IssueEntity.fetchOne(db, key: ref.id)
                ?? issue(identifier: ref.identifier, teamIds: teamIds, db: db)
            if let issue = found {
                let status = try resolvedStatus(issue, db: db)
                return .init(
                    id: issue.id,
                    icon: .glyph(status.iconName, status.color),
                    primary: issue.title.isEmpty ? "Untitled issue" : issue.title,
                    secondary: issue.identifier,
                    open: .issue(issue.id)
                )
            }
        }
        return memberRow(ref)
    }

    private static func memberRow(_ ref: EntityRef) -> EntityPreviewModel.Row {
        .init(
            id: "\(ref.kind):\(ref.id)",
            icon: .glyph(EntityChipIcon.glyph(for: ref), nil),
            primary: EntityPreview.chipLabel(ref),
            secondary: EntityPreview.chipDetail(ref),
            open: memberOpen(ref)
        )
    }

    /// Where a member row goes: an entity with a detail screen of its own
    /// opens it by id, the settings-bound kinds their list page.
    private static func memberOpen(_ ref: EntityRef) -> EntityNavigation? {
        switch ref.kind {
        case "issue": .issue(ref.id)
        case "board": .board(ref.id)
        case "session": .session(ref.id)
        case "comment", "attachment": nil
        default: slimOpen(ref)
        }
    }

    // MARK: Helpers

    private static func teamStatuses(db: Database, teamId: String?) throws -> [ResolvedIssueStatus] {
        guard let teamId else { return IssueStatusResolver.teamStatusesOrFallback([]) }
        let rows = try IssueStatusEntity.filter(Column("team_id") == teamId).fetchAll(db)
        return IssueStatusResolver.teamStatusesOrFallback(rows)
    }

    /// #EXP-2079: against the ISSUE's own team's statuses (its board's).
    private static func resolvedStatus(_ issue: IssueEntity, db: Database) throws -> ResolvedIssueStatus {
        let scope = try String.fetchOne(
            db, sql: "SELECT team_id FROM boards WHERE id = ?", arguments: [issue.boardId]
        )
        return IssueStatusResolver.resolve(issue, team: try teamStatuses(db: db, teamId: scope))
    }

    private static func categoryLabel(_ category: IssueStatusCategory) -> String {
        switch category {
        case .backlog: "Backlog"
        case .unstarted: "Unstarted"
        case .started: "Started"
        case .completed: "Completed"
        case .cancelled: "Cancelled"
        case .duplicate: "Duplicate"
        }
    }

    private static func capitalized(_ text: String) -> String {
        guard let first = text.first else { return text }
        return first.uppercased() + text.dropFirst()
    }

    /// Future instants (invite expiry) in the long wording: "in 3 days".
    private static func relativeDate(_ wire: String) -> String {
        guard let date = WireTimestamps.parse(wire) else { return "" }
        let formatter = RelativeDateTimeFormatter()
        formatter.locale = Locale(identifier: "en_US")
        formatter.unitsStyle = .full
        return formatter.localizedString(for: date, relativeTo: Date())
    }
}
