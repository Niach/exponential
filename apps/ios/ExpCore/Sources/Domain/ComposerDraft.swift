import Foundation

/// #FEED-219: every composer's synced DRAFT. Pure and locked by
/// `packages/domain-contract/fixtures/composer-draft.json` (`keys`,
/// `unparsable`, `writes`, `fields`, `debounceMs`), mirrored from
/// `src/composer-draft.ts`; the fixture's `$comment` holds the rules.
public enum ComposerDraft {
    public enum Kind: String, CaseIterable, Equatable, Sendable {
        case comment
        case reply
        case session
        case agent
        case app
        case newChat
        /// #EXP-2696: THE New composer, one row per person (`new:<userId>`).
        case new
    }

    /// The target a composer writes to.
    public struct Target: Equatable, Hashable, Sendable {
        public let kind: Kind
        public let id: String

        public init(kind: Kind, id: String) {
            self.kind = kind
            self.id = id
        }

        public static func comment(_ issueId: String) -> Target { Target(kind: .comment, id: issueId) }
        public static func reply(_ topCommentId: String) -> Target { Target(kind: .reply, id: topCommentId) }
        public static func session(_ sessionId: String) -> Target { Target(kind: .session, id: sessionId) }
        public static func agent(_ agentId: String) -> Target { Target(kind: .agent, id: agentId) }
        public static func app(_ appId: String) -> Target { Target(kind: .app, id: appId) }
        public static func newChat(_ teamId: String) -> Target { Target(kind: .newChat, id: teamId) }
        /// #EXP-2696: THE New composer's row, keyed by the viewer's user id.
        public static func new(_ userId: String) -> Target { Target(kind: .new, id: userId) }

        public var key: String { "\(kind.rawValue):\(id)" }
    }

    /// The fixture's debounce after the last keystroke.
    public static let debounceMs = 800

    public static func key(_ target: Target) -> String { target.key }

    /// An unknown kind or a missing id = nil (a client ignores that row).
    public static func parse(_ key: String) -> Target? {
        guard let colon = key.firstIndex(of: ":"), colon != key.startIndex else { return nil }
        let id = String(key[key.index(after: colon)...])
        guard !id.isEmpty, let kind = Kind(rawValue: String(key[..<colon])) else { return nil }
        return Target(kind: kind, id: id)
    }

    public enum Write: Equatable, Sendable {
        case upsert(String)
        case delete
    }

    /// What writing the field's text does to the row: empty or whitespace
    /// only deletes it, anything else upserts it verbatim.
    public static func write(_ text: String) -> Write {
        text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .delete : .upsert(text)
    }

    public struct FieldInput: Equatable, Sendable {
        /// The field's text right now.
        public var field: String
        /// The person edited the field since the composer opened.
        public var edited: Bool
        /// This client's own write, not yet echoed back by the shape.
        public var local: String?
        /// The synced row's text (nil = no row).
        public var synced: String?

        public init(field: String, edited: Bool, local: String?, synced: String?) {
            self.field = field
            self.edited = edited
            self.local = local
            self.synced = synced
        }
    }

    /// What the field shows.
    public static func field(_ input: FieldInput) -> String {
        if input.edited { return input.field }
        return input.local ?? input.synced ?? ""
    }

    // MARK: - #EXP-2696 the New composer's state

    /// What a `new` row restores besides its text (`state`, jsonb).
    public struct State: Equatable, Sendable {
        public struct Issue: Equatable, Sendable {
            public var title: String
            public var teamId: String?
            public var boardId: String?
            public var status: String?
            public var priority: Int?
            public var assigneeId: String?
            public var labelIds: [String]

            public init(
                title: String = "", teamId: String? = nil, boardId: String? = nil, status: String? = nil,
                priority: Int? = nil, assigneeId: String? = nil, labelIds: [String] = []
            ) {
                self.title = title
                self.teamId = teamId
                self.boardId = boardId
                self.status = status
                self.priority = priority
                self.assigneeId = assigneeId
                self.labelIds = labelIds
            }
        }

        public struct Picks: Equatable, Sendable {
            public var deviceId: String?
            public var account: String?
            public var model: String?
            public var effort: String?
            public var repositoryId: String?

            public init(
                deviceId: String? = nil, account: String? = nil, model: String? = nil, effort: String? = nil,
                repositoryId: String? = nil
            ) {
                self.deviceId = deviceId
                self.account = account
                self.model = model
                self.effort = effort
                self.repositoryId = repositoryId
            }
        }

        /// A `new-composer.json` tab value (nil = the composer's default).
        public var tab: String?
        /// The tab's target's name when written (#EXP-2974; older rows: nil).
        public var tabName: String?
        /// nil = every team (`all`).
        public var teams: [String]?
        public var issue: Issue?
        public var picks: Picks
        public var attachmentIds: [String]
        public var expanded: Bool

        public init(
            tab: String? = nil, tabName: String? = nil, teams: [String]? = nil, issue: Issue? = nil, picks: Picks = Picks(),
            attachmentIds: [String] = [], expanded: Bool = false
        ) {
            self.tab = tab
            self.tabName = tabName
            self.teams = teams
            self.issue = issue
            self.picks = picks
            self.attachmentIds = attachmentIds
            self.expanded = expanded
        }

        /// The row's jsonb, as the wire and the fixture spell it.
        public var json: [String: Any] {
            var picks: [String: Any] = [:]
            if let value = self.picks.deviceId { picks["deviceId"] = value }
            if let value = self.picks.account { picks["account"] = value }
            if let value = self.picks.model { picks["model"] = value }
            if let value = self.picks.effort { picks["effort"] = value }
            if let value = self.picks.repositoryId { picks["repositoryId"] = value }
            let issue: Any = self.issue.map { issue -> [String: Any] in
                [
                    "title": issue.title,
                    "teamId": issue.teamId ?? NSNull(),
                    "boardId": issue.boardId ?? NSNull(),
                    "status": issue.status ?? NSNull(),
                    "priority": issue.priority ?? NSNull(),
                    "assigneeId": issue.assigneeId ?? NSNull(),
                    "labelIds": issue.labelIds,
                ]
            } ?? NSNull()
            return [
                "tab": tab ?? NSNull(),
                "tabName": tabName ?? NSNull(),
                "teams": teams ?? "all",
                "issue": issue,
                "picks": picks,
                "attachmentIds": attachmentIds,
                "expanded": expanded,
            ]
        }

        /// The jsonb as JSON text (sorted keys: equal states write equal text).
        public var jsonText: String {
            guard let data = try? JSONSerialization.data(withJSONObject: json, options: [.sortedKeys]) else { return "{}" }
            return String(decoding: data, as: UTF8.self)
        }
    }

    /// What the viewer has right now (a restore clamps to it).
    public struct Available: Equatable, Sendable {
        public var teamIds: [String]
        public var deviceIds: [String]
        public var repositoryIds: [String]

        public init(teamIds: [String], deviceIds: [String], repositoryIds: [String]) {
            self.teamIds = teamIds
            self.deviceIds = deviceIds
            self.repositoryIds = repositoryIds
        }
    }

    /// Fixture `emptyState`.
    public static let emptyState = State()

    /// A synced state (the row's parsed jsonb, any shape) clamped to what the
    /// viewer has now (`restoreCases`): the tab is never clamped (#EXP-2974:
    /// `composerTabs` says whether its target is there; malformed = nil), lost teams drop (none left = all), a vanished device or repository
    /// drops from the picks, anything malformed = the empty state.
    public static func restore(raw: Any?, available: Available) -> State {
        guard let raw = raw as? [String: Any] else { return emptyState }
        func str(_ value: Any?) -> String? {
            guard let value = value as? String, !value.isEmpty else { return nil }
            return value
        }
        let tab = str(raw["tab"]).flatMap { NewComposer.kind($0) == nil ? nil : $0 }
        let teams = ((raw["teams"] as? [Any]) ?? []).compactMap { $0 as? String }.filter { available.teamIds.contains($0) }
        let p = raw["picks"] as? [String: Any] ?? [:]
        var picks = State.Picks()
        if let deviceId = str(p["deviceId"]), available.deviceIds.contains(deviceId) { picks.deviceId = deviceId }
        picks.account = str(p["account"])
        picks.model = str(p["model"])
        picks.effort = str(p["effort"])
        if let repositoryId = str(p["repositoryId"]), available.repositoryIds.contains(repositoryId) {
            picks.repositoryId = repositoryId
        }
        var issue: State.Issue?
        if let i = raw["issue"] as? [String: Any] {
            // JSON numbers only (a bool bridges to NSNumber too).
            let priority = (i["priority"] as? NSNumber).flatMap { CFGetTypeID($0) == CFBooleanGetTypeID() ? nil : $0.intValue }
            issue = State.Issue(
                title: i["title"] as? String ?? "",
                teamId: str(i["teamId"]),
                boardId: str(i["boardId"]),
                status: str(i["status"]),
                priority: priority,
                assigneeId: str(i["assigneeId"]),
                labelIds: ((i["labelIds"] as? [Any]) ?? []).compactMap { $0 as? String }
            )
        }
        return State(
            tab: tab,
            tabName: tab == nil ? nil : str(raw["tabName"]),
            teams: teams.isEmpty ? nil : teams,
            issue: issue,
            picks: picks,
            attachmentIds: ((raw["attachmentIds"] as? [Any]) ?? []).compactMap { $0 as? String },
            expanded: raw["expanded"] as? Bool == true
        )
    }

    /// `restore` over the row's JSON text (nil / garbage = the empty state).
    public static func restore(json: String?, available: Available) -> State {
        guard let json, let data = json.data(using: .utf8) else { return emptyState }
        return restore(raw: try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]), available: available)
    }
}
