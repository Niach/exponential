import ExpCore
import ExpUI
import Foundation
import GRDB
import Intents
import OSLog
import SwiftUI
import UIKit

private let logger = Logger(subsystem: "at.exponential", category: "ShareTargets")

/// EXP-1635: keeps what the share extension reads current: one observation
/// per signed-in account over the agents, the root sessions and the devices,
/// throttled (a session row moves on every turn), writes
/// `SharedShareMirror`, and donates every account's system share sheet rows
/// (`DirectShareDonations`) and app icon long-press entries (#EXP-1638,
/// `AppShortcutItems`) together.
@MainActor
final class ShareTargetsPublisher {
    /// One pass per account at most this often.
    private static let throttle: Duration = .seconds(5)
    /// Recent chats mirrored: more than the sheet's cap, so a chat that
    /// leaves the donation still resolves.
    nonisolated private static let chatLimit = 12

    private let auth: AuthRepository
    private let db: DatabaseManager
    private var tasks: [String: Task<Void, Never>] = [:]
    private var donated: [String: [DirectShareDonations.Row]] = [:]
    private var shortcuts: [String: [AppShortcuts.Entry]] = [:]

    init(auth: AuthRepository, db: DatabaseManager) {
        self.auth = auth
        self.db = db
    }

    /// Reconcile with `auth.accounts` (call when they may have changed).
    func refresh() {
        let signedIn = auth.accounts.filter { $0.token != nil }
        let desired = Set(signedIn.map(\.id))
        for (accountId, task) in tasks where !desired.contains(accountId) {
            task.cancel()
            tasks[accountId] = nil
            donated[accountId] = nil
            shortcuts[accountId] = nil
        }
        for account in signedIn where tasks[account.id] == nil {
            start(accountId: account.id, userId: account.userId)
        }
        donate()
    }

    private func start(accountId: String, userId: String?) {
        guard let pool = try? db.pool(forAccountId: accountId) else { return }
        let observation = ValueObservation.tracking { db in
            try Self.read(db, userId: userId)
        }.removeDuplicates()
        tasks[accountId] = Task { @MainActor [weak self] in
            do {
                let values = observation.values(in: pool, bufferingPolicy: .bufferingNewest(1))
                for try await snapshot in values {
                    guard let self else { return }
                    SharedShareMirror.write(accountId: accountId, snapshot.targets)
                    self.donated[accountId] = snapshot.rows
                    self.shortcuts[accountId] = snapshot.shortcuts
                    self.donate()
                    try await Task.sleep(for: Self.throttle)
                }
            } catch is CancellationError {
            } catch {
                logger.error("Share targets stream ended: \(error.localizedDescription)")
            }
        }
    }

    /// #EXP-2782 (no active account): every signed-in account's rows, each
    /// server's in turn (the home account first), once the home account's
    /// first read landed (a launch must not wipe the donations before it);
    /// signed out = none. #EXP-1638: the app shortcuts merge the same way.
    private func donate() {
        guard auth.hasAuthenticatedAccount else {
            AppShortcutItems.publish([])
            return DirectShareDonations.donate([])
        }
        let ids = auth.signedInHomeFirst.map(\.id)
        guard let home = ids.first, donated[home] != nil else { return }
        AppShortcutItems.publish(AllAccounts.appShortcuts(ids.compactMap { shortcuts[$0] }))
        let rows = ids.compactMap { id in donated[id].map { AllAccounts.Tagged(accountId: id, value: $0) } }
        DirectShareDonations.donate(
            AllAccounts.interleave(rows, limit: ShareTargets.DirectShare.maxEntries, id: \.id).map(\.value)
        )
    }

    /// One account's mirror plus its donation rows.
    private struct Snapshot: Equatable, Sendable {
        let targets: MirroredShareTargets
        let rows: [DirectShareDonations.Row]
        /// #EXP-1638 / #EXP-1830: the long-press menu (statics + chat entries).
        let shortcuts: [AppShortcuts.Entry]
    }

    nonisolated private static func read(_ db: Database, userId: String?) throws -> Snapshot {
        let definitions = try AgentDefinitionEntity.fetchAll(db)
        // #EXP-1990 (`agentChatOf`): each agent's chat, as `SessionSealer`
        // reads it: a team agent's group chat, else my own conversation.
        var conversationByAgent: [String: SessionEntity] = [:]
        for agent in definitions {
            conversationByAgent[agent.id] = try AgentSettings.agentChat(db: db, agentId: agent.id, me: userId)
        }
        let conversations = conversationByAgent.values.sorted { ($0.createdAt, $0.id) < ($1.createdAt, $1.id) }
        let agents = definitions.map { agent -> MirroredAgent in
            MirroredAgent(
                id: agent.id,
                teamId: agent.teamId,
                name: agent.name,
                glyph: BoardTypeDisplay.iconName(for: agent.icon) ?? SessionTree.ListCopy.agentDefaultIcon,
                color: agent.color ?? SessionTree.ListCopy.agentDefaultColor,
                sortOrder: agent.sortOrder,
                role: agent.role,
                ownerId: agent.ownerId,
                conversation: conversationByAgent[agent.id].map(sealRoot)
            )
        }
        let roots = try SessionEntity.fetchAll(db, sql: """
            SELECT * FROM "sessions"
            WHERE "parent_id" IS NULL AND "agent_id" IS NULL AND "app_id" IS NULL
              AND "seal_public_key" IS NULL AND "sealed_title" IS NULL
            ORDER BY "updated_at" DESC LIMIT ?
            """, arguments: [chatLimit])
        let chats = roots
            .filter { userId == nil || $0.userId == userId || $0.shared }
            .map { root in
                MirroredChat(
                    title: root.openedTitle ?? ShareTargets.Copy.newChat,
                    updatedAt: root.updatedAt,
                    root: sealRoot(root)
                )
            }
        let deviceRows = try DeviceEntity.fetchAll(db)
        let users = try UserEntity.fetchAll(db)
        let teamIds = Set(try TeamEntity.fetchAll(db).map(\.id))
        let rowIds = Dictionary(grouping: deviceRows, by: \.deviceId).mapValues { $0.map(\.id) }
        // #EXP-2466: a pickable cloud device (a send wakes it) counts as online.
        let cloudStates = try CloudDeviceRows.fetchStates(db)
        let devices = DeviceQueries.compose(rows: deviceRows, users: users, teamIds: teamIds, userId: userId)
            // #EXP-2746: a phone runs only the launch composer's `local` agent
            // (the share's start names no agent or model).
            .filter { $0.hasRunnableAgent && !$0.isPhone }
            .map { device in
                MirroredDevice(
                    deviceId: device.deviceId,
                    rowIds: rowIds[device.deviceId] ?? [],
                    label: LaunchVocabulary.deviceName(device),
                    glyph: DeviceIconDisplay.iconName(for: device),
                    online: CloudDeviceRows.presence(device, states: cloudStates).pickable,
                    isDefault: device.isDefaultDevice,
                    isMine: device.owner == nil,
                    sharedTeamIds: device.sharedTeamIds
                )
            }
        let targets = MirroredShareTargets(userId: userId, agents: agents, chats: chats, devices: devices)
        let entries = ShareTargets.directShareEntries(
            agents: agents,
            chats: roots.map { root in
                ShareTargets.Chat(
                    id: root.id,
                    title: root.openedTitle ?? ShareTargets.Copy.newChat,
                    updatedAt: root.updatedAt,
                    agentId: root.agentId
                )
            },
            me: userId
        )
        let agentById = Dictionary(uniqueKeysWithValues: agents.map { ($0.id, $0) })
        let rows = entries.map { entry -> DirectShareDonations.Row in
            guard case let .agent(id)? = ShareTargets.parseDirectShareId(entry.id), let agent = agentById[id],
                  !AgentOrdering.isAssistant(role: agent.role) else {
                return DirectShareDonations.Row(id: entry.id, title: entry.title, glyph: nil, color: nil)
            }
            return DirectShareDonations.Row(id: entry.id, title: entry.title, glyph: agent.glyph, color: agent.color)
        }
        // #EXP-1638 / #EXP-1830 (app-shortcuts.json): the Assistant, then
        // the recent chats; an own agent conversation is
        // its agent's entry, a sealed plain chat never reaches the OS (the
        // roots query already drops them; `sealed` restates it).
        let visible = definitions.filter { AgentOrdering.visibleAgent(role: $0.role, ownerId: $0.ownerId, me: userId) }
        // #EXP-1987: the viewer's ONE Assistant whatever its team: the one in
        // a team not synced here (their personal team after the move), else
        // theirs in a team (one per team before it).
        let mine = visible.filter { AgentOrdering.isAssistant(role: $0.role) && $0.ownerId == userId }
        let assistant = mine.first { !teamIds.contains($0.teamId) } ?? mine.first
        let shortcuts = AppShortcuts.appShortcuts(AppShortcuts.Input(
            assistant: assistant.map { AppShortcuts.Assistant(id: $0.id, name: $0.name) },
            agents: visible.map { agent in
                AppShortcuts.Agent(
                    id: agent.id, name: agent.name, icon: BoardTypeDisplay.iconName(for: agent.icon), color: agent.color
                )
            },
            chats: (conversations + roots).map { root in
                AppShortcuts.Chat(
                    id: root.id,
                    title: root.openedTitle ?? ShareTargets.Copy.newChat,
                    updatedAt: root.updatedAt,
                    agentId: root.agentId,
                    sealed: root.sealKey != nil || root.sealedTitle != nil
                )
            }
        ))
        return Snapshot(targets: targets, rows: rows, shortcuts: shortcuts)
    }

    nonisolated private static func sealRoot(_ root: SessionEntity) -> MirroredSealRoot {
        MirroredSealRoot(
            id: root.rootId,
            teamId: root.teamId,
            deviceId: root.deviceId,
            shared: root.shared,
            publicKey: root.sealKey?.publicKey,
            epoch: root.sealKey?.epoch,
            clearTree: root.clearTree
        )
    }
}

/// `INSendMessageIntent` donations: what puts agents and chats into the
/// system share sheet's top row. The share extension reads the
/// `conversationIdentifier` back (`ShareTargets.parseDirectShareId`).
enum DirectShareDonations {
    struct Row: Equatable, Sendable {
        let id: String
        let title: String
        /// An agent's registry glyph and colour; nil = no image (the
        /// Assistant's brand mark and a chat wear the app's own).
        let glyph: String?
        let color: String?
    }

    private static let groupIdentifier = "exp-direct-share"
    private static let signatureKey = "direct_share_signature_v1"

    /// Replaces the donations; a no-op while the rows stand (the system ranks
    /// by recency, so the first row is donated last).
    @MainActor
    static func donate(_ rows: [Row]) {
        let signature = rows.map { "\($0.id)\u{1}\($0.title)\u{1}\($0.glyph ?? "")\u{1}\($0.color ?? "")" }
            .joined(separator: "\u{2}")
        let defaults = UserDefaults.standard
        guard defaults.string(forKey: signatureKey) != signature else { return }
        defaults.set(signature, forKey: signatureKey)
        let interactions = rows.reversed().map(interaction)
        INInteraction.delete(with: groupIdentifier) { _ in
            for interaction in interactions {
                interaction.donate { error in
                    if let error { logger.error("Share donation failed: \(error.localizedDescription)") }
                }
            }
        }
    }

    @MainActor
    private static func interaction(_ row: Row) -> INInteraction {
        let intent = INSendMessageIntent(
            recipients: nil,
            outgoingMessageType: .outgoingMessageText,
            content: nil,
            speakableGroupName: INSpeakableString(spokenPhrase: row.title),
            conversationIdentifier: row.id,
            serviceName: nil,
            sender: nil,
            attachments: nil
        )
        if let glyph = row.glyph, let data = iconData(glyph: glyph, color: row.color) {
            intent.setImage(INImage(imageData: data), forParameterNamed: \.speakableGroupName)
        }
        let interaction = INInteraction(intent: intent, response: nil)
        interaction.direction = .outgoing
        interaction.groupIdentifier = groupIdentifier
        return interaction
    }

    /// The agent's glyph on the bubble's muted disc.
    @MainActor
    private static func iconData(glyph: String, color: String?) -> Data? {
        let side: CGFloat = 120
        guard let icon = AppIcons.uiImage(glyph, pointSize: side / 2) else { return nil }
        let tint = color.flatMap { UIColor(Color(storedHex: $0) ?? .white) } ?? .white
        let image = UIGraphicsImageRenderer(size: CGSize(width: side, height: side)).image { context in
            // iOS shows it on its own surfaces: one icon for both looks.
            UIColor(DesignTokens.Palette.muted).resolvedColor(with: UITraitCollection(userInterfaceStyle: .dark)).setFill()
            context.cgContext.fillEllipse(in: CGRect(x: 0, y: 0, width: side, height: side))
            icon.withTintColor(tint, renderingMode: .alwaysOriginal)
                .draw(in: CGRect(x: side / 4, y: side / 4, width: side / 2, height: side / 2))
        }
        return image.pngData()
    }
}
