import Foundation
import GRDB

// #EXP-1456: where an inbox row (and its push) opens ×4. An issue row opens
// its issue; an issue-less row naming a session opens that session (an
// agent's question or plan, a mention, a wall); #EXP-1534: an
// `agent_signed_out` row opens its device's settings; #VAPP-356: an app's own
// notification opens the app on its screen; `sessionTarget` is the S-3
// session-open rule; #EXP-1987 `inboxRowListed`: which team's inbox lists it. fixtures/inbox-route.json; mirrors: TS
// `src/inbox-route.ts`, desktop `domain::inbox_route`, Android
// `domain/InboxRoute.kt`.
public enum InboxRoute {
    public enum RowTarget: Equatable, Sendable {
        /// `resultsFace` = an `agent_message` about the issue (EXP-933).
        case issue(id: String, resultsFace: Bool)
        case session(id: String)
        /// #EXP-1534: the Devices page with this device's settings open
        /// (`id` = the devices row id).
        case device(id: String)
        /// #VAPP-356: the app on its screen.
        case app(AppTarget)
        case none
    }

    /// #VAPP-356: an app on one of its screens (nil = its home).
    public struct AppTarget: Equatable, Sendable {
        public let appId: String
        public let screen: String?
        public let params: [String: String]

        public init(appId: String, screen: String? = nil, params: [String: String] = [:]) {
            self.appId = appId
            self.screen = screen
            self.params = params
        }
    }

    public enum SessionTarget: Equatable, Sendable {
        /// The agent's page (its channel).
        case agent(agentId: String)
        /// The chat; `sessionId` = the child page it opens on (nil = the
        /// Conversation).
        case chat(chatId: String, sessionId: String?)
        /// The session on its own screen.
        case session(id: String)
    }

    /// The issue-less types an inbox lists.
    static let sessionRowTypes: Set<String> = [
        DomainContract.notificationTypeAgentMessage,
        DomainContract.notificationTypeSessionBlocked,
    ]

    private static func nonEmpty(_ value: String?) -> String? {
        guard let value, !value.isEmpty else { return nil }
        return value
    }

    /// #EXP-1987: whether team `teamId`'s inbox (nil = every team) lists a
    /// row, its badge and Mark all read alike. `rowTeamId` = the row's own
    /// team, else its issue's board's team (nil = unknown); `teamIds` = the
    /// synced teams rows (never a personal team). `agent_signed_out` and a
    /// session row of a team the viewer does not sync (the Assistant's chat
    /// in the personal team) list in every team. fixtures/inbox-route.json
    /// `listCases`.
    public static func inboxRowListed<Teams: Collection<String>>(
        type: String, rowTeamId: String?, issueId: String?, teamId: String?, teamIds: Teams
    ) -> Bool {
        if nonEmpty(issueId) != nil {
            guard let rowTeamId else { return false }
            return teamId == nil || rowTeamId == teamId
        }
        if type == DomainContract.notificationTypeAgentSignedOut { return true }
        guard sessionRowTypes.contains(type) else { return false }
        guard let teamId else { return true }
        guard let rowTeamId else { return true }
        return rowTeamId == teamId || !teamIds.contains(rowTeamId)
    }

    public static func inboxRowTarget(
        type: String, issueId: String?, sessionId: String?, deviceId: String? = nil,
        appId: String? = nil, appScreen: String? = nil, appParams: String? = nil
    ) -> RowTarget {
        if let issueId = nonEmpty(issueId) {
            return .issue(id: issueId, resultsFace: type == DomainContract.notificationTypeAgentMessage)
        }
        if sessionRowTypes.contains(type), let sessionId = nonEmpty(sessionId) {
            return .session(id: sessionId)
        }
        if type == DomainContract.notificationTypeAgentSignedOut, let deviceId = nonEmpty(deviceId) {
            return .device(id: deviceId)
        }
        if type == DomainContract.notificationTypeAgentMessage, let appId = nonEmpty(appId) {
            return .app(AppTarget(appId: appId, screen: nonEmpty(appScreen), params: Self.appParams(appParams)))
        }
        return .none
    }

    /// #VAPP-356: what an app's push carries in its data (`pushAppKeys`).
    public enum PushAppKeys {
        public static let appId = "appId"
        public static let screen = "appScreen"
        public static let params = "appParams"
    }

    /// #VAPP-356 (`pushAppCases`): the app screen a tapped push opens; nil =
    /// no app's push.
    public static func pushAppTarget(_ data: [AnyHashable: Any]) -> AppTarget? {
        func value(_ key: String) -> String? { nonEmpty(data[key] as? String) }
        guard let appId = value(PushAppKeys.appId), value("issueId") == nil, value("sessionId") == nil else { return nil }
        return AppTarget(appId: appId, screen: value(PushAppKeys.screen), params: appParams(value(PushAppKeys.params)))
    }

    /// A screen's params off their JSON object text (the push's data, the
    /// row's jsonb): malformed or no object = none, a value that is no
    /// string is dropped.
    static func appParams(_ json: String?) -> [String: String] {
        guard let json, let object = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return [:] }
        return object.compactMapValues { $0 as? String }
    }

    /// `agentId` + `userId` are the ROOT's (a child resolves through its root).
    /// #EXP-1990: a team agent's group chat (`groupChat`: the root is its
    /// agent's `agents.groupChatId`) is every member's chat with it.
    public static func sessionTarget(
        id: String, rootId: String?, agentId: String?, userId: String?, viewerId: String?,
        groupChat: Bool = false
    ) -> SessionTarget {
        let root = rootId ?? id
        if let agentId {
            return root == id && (userId == viewerId || groupChat)
                ? .agent(agentId: agentId)
                : .session(id: id)
        }
        return .chat(chatId: root, sessionId: root == id ? nil : id)
    }
}

extension InboxRoute {
    /// #EXP-2974 NEEDS YOU FIRST: the newest waiting questions and plans above
    /// the notifications (`needsYou`, `needsYouCases`).
    public enum Waiting {
        public static let max = 2

        public enum Copy {
            public static let title = "Needs you"
            public static let viewAll = "View all"
            public static let updates = "Updates"
            public static let plan = "Plan"
            public static let question = "Question"
            public static let separator = " · "
        }

        public enum TestIds {
            public static let section = "inbox-needs-you"
            public static let row = "inbox-needs-you-row"
            public static let viewAll = "inbox-needs-you-all"
            public static let updates = "inbox-updates"
        }

        /// One of THE Needs you list's rows with its session's team (nil =
        /// the Assistant's).
        public struct Input: Equatable, Sendable {
            public let messageId: String
            public let kind: NeedsYou.Kind
            public let title: String
            public let chat: String
            public let age: String
            public let teamId: String?

            public init(messageId: String, kind: NeedsYou.Kind, title: String, chat: String, age: String, teamId: String?) {
                self.messageId = messageId
                self.kind = kind
                self.title = title
                self.chat = chat
                self.age = age
                self.teamId = teamId
            }

            public init(_ row: NeedsYou.Row, teamId: String?) {
                self.init(messageId: row.messageId, kind: row.kind, title: row.title, chat: row.chat, age: row.age, teamId: teamId)
            }
        }

        public struct Row: Equatable, Sendable, Identifiable {
            public let messageId: String
            /// An icon concept (`Dock.Icons`).
            public let icon: String
            public let label: String
            public let title: String
            public let age: String
            public var id: String { messageId }

            public init(messageId: String, icon: String, label: String, title: String, age: String) {
                self.messageId = messageId
                self.icon = icon
                self.label = label
                self.title = title
                self.age = age
            }
        }

        public struct Section: Equatable, Sendable {
            /// Every listed waiting row, shown or not.
            public let count: Int
            public let rows: [Row]

            public init(count: Int, rows: [Row]) {
                self.count = count
                self.rows = rows
            }
        }
    }

    /// The section over the notifications of team `teamId`'s inbox (nil =
    /// every team); nil = nothing waits, no section.
    public static func inboxNeedsYou(_ rows: [Waiting.Input], teamId: String?) -> Waiting.Section? {
        let listed = rows.filter { teamId == nil || $0.teamId == nil || $0.teamId == teamId }
        guard !listed.isEmpty else { return nil }
        return Waiting.Section(count: listed.count, rows: listed.prefix(Waiting.max).map { row in
            let plan = row.kind == .plan
            return Waiting.Row(
                messageId: row.messageId,
                icon: plan ? Dock.Icons.plan : Dock.Icons.question,
                label: [plan ? Waiting.Copy.plan : Waiting.Copy.question, row.chat.trimmingCharacters(in: .whitespacesAndNewlines)]
                    .filter { !$0.isEmpty }
                    .joined(separator: Waiting.Copy.separator),
                title: row.title,
                age: row.age
            )
        })
    }
}

extension InboxRoute {
    /// `sessionTarget` over the local store: the row, then its root's
    /// `agentId` + `userId`. A session this client has not synced opens as a
    /// session (the session route's not-found state), never nothing.
    public static func sessionTarget(db: Database, sessionId: String, viewerId: String?) throws -> SessionTarget {
        guard let session = try SessionQueries.session(db: db, id: sessionId) else {
            return .session(id: sessionId)
        }
        let root = session.rootId == session.id
            ? session
            : try SessionQueries.session(db: db, id: session.rootId)
        guard let root else { return .session(id: sessionId) }
        return sessionTarget(
            id: session.id, rootId: session.rootId,
            agentId: root.agentId, userId: root.userId, viewerId: viewerId,
            groupChat: try AgentSettings.isGroupChatRoot(db: db, rootId: root.id, agentId: root.agentId)
        )
    }

    /// waiting-cards.json DEEP LINKS: where a jump INTO a session's message lands.
    public enum Landing: Equatable, Sendable {
        /// THE plan page of the chat `rootId`, on the plan `messageId`.
        case plan(rootId: String, messageId: String)
        /// The chat `rootId`'s Conversation, the pending deep link on `messageId`.
        case card(rootId: String, messageId: String)
        /// No card to reach: the session by `sessionTarget`.
        case session
    }

    /// An inbox row's or a push's jump into `messageId` (the push's
    /// `messageId`, else the session's waiting card): a plan opens THE plan
    /// page, a question its chat at the card (the chat lands a descendant's
    /// card in that session, `waitingTarget`). `rootId` = the session's root
    /// (synced, else the push's `rootId`); none = the session's own route. A
    /// session opening on its own screen (`.session`) keeps it.
    public static func landing(target: SessionTarget?, rootId: String?, messageId: String?, plan: Bool) -> Landing {
        guard let rootId, !rootId.isEmpty, let messageId, !messageId.isEmpty else { return .session }
        if plan { return .plan(rootId: rootId, messageId: messageId) }
        if case .session = target { return .session }
        return .card(rootId: rootId, messageId: messageId)
    }
}
