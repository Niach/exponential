import Foundation

/// #EXP-1830: the home screen widgets, a 1:1 port of the TS reference
/// `packages/domain-contract/src/home-widgets.ts` (Android
/// `domain/HomeWidgets.kt`), locked by `fixtures/home-widgets.json`
/// (`HomeWidgetsTests`). The fixture's `$comment` holds the rules.
///
/// Foundation only (with `SharedAppGroup`): the widget extension compiles
/// this file on its own, without the rest of ExpCore (no GRDB). The app
/// writes `Snapshot` into the app group; the widgets read it and fold it here.
public enum HomeWidgets {
    // MARK: - Fixture constants

    public enum Kind: String, CaseIterable, Sendable {
        case board
        case myIssues = "my-issues"
        case needsYou = "needs-you"
        case app
    }

    public enum Copy {
        public static let myIssues = "My issues"
        public static let needsYou = "Needs you"
        public static let emptyIssues = "No open issues"
        public static let emptyNeedsYou = "Nothing needs you"
        public static let signedOut = "Sign in to Exponential"
        public static let sealedRow = "Encrypted chat"
        public static let pickBoard = "Board"
        public static let pickTeams = "Teams"
        public static let boardGallery = "Board"
        public static let boardGalleryDescription = "A board's open issues."
        public static let myIssuesGalleryDescription = "Your open issues."
        public static let needsYouGalleryDescription = "Plans and questions waiting on you."
        public static let pickApp = "App"
        public static let appGallery = "App"
        public static let appGalleryDescription = "A value from one of your apps."
        public static let emptyApps = "No app widgets"
        public static let noValue = "–"
        public static let logged = "Logged"
        public static let gone = "Not available"
        public static let cancel = "Cancel"
        public static let failed = "Not saved, tap again"
    }

    /// Fixture `icons` (concepts, `packages/icons/icons.json`).
    public enum Icons {
        public static let myIssues = "nav-my-issues"
        public static let needsYou = "nav-needs-you"
        public static let plan = "coding-plan"
        public static let question = "ui-help"
        public static let logged = "ui-check"
    }

    public static let openCategories = ["started", "unstarted", "backlog"]
    public static let categoryOrder = ["started", "unstarted", "backlog"]

    public enum Capacity {
        public static let small = 3
        public static let medium = 3
        public static let large = 8
    }

    public enum Look {
        public static let padding: Double = 14
        public static let headerGap: Double = 8
        public static let rowHeight: Double = 28
        public static let glyph: Double = 16
        public static let valueText: Double = 32
        public static let buttonHeight: Double = 32
        public static let buttonGap: Double = 8
        public static let buttonRadius: Double = 8
        public static let buttonColumn: Double = 140
    }

    /// Fixture `appButtons`: how many of an app widget's actions a size offers.
    public enum AppButtons {
        public static let small = 1
        public static let medium = 3
    }

    /// contract `issuePriority.displayOrder` (urgent first, none last;
    /// `IssuePriority.displayOrder`, restated so this file stands alone).
    public static let priorityOrder = ["urgent", "high", "medium", "low", "none"]

    // MARK: - Issue lists

    public struct Status: Codable, Equatable, Sendable {
        public let id: String
        public let category: String
        public let color: String
        public let sortOrder: Double

        public init(id: String, category: String, color: String, sortOrder: Double) {
            self.id = id
            self.category = category
            self.color = color
            self.sortOrder = sortOrder
        }
    }

    public struct Issue: Codable, Equatable, Sendable {
        public let id: String
        public let identifier: String
        public let title: String
        public let statusId: String
        public let boardId: String
        public let teamId: String
        public let priority: String
        public let sortOrder: Double
        public let assigneeId: String?
        public let updatedAt: String

        public init(
            id: String, identifier: String, title: String, statusId: String, boardId: String, teamId: String,
            priority: String, sortOrder: Double, assigneeId: String?, updatedAt: String
        ) {
            self.id = id
            self.identifier = identifier
            self.title = title
            self.statusId = statusId
            self.boardId = boardId
            self.teamId = teamId
            self.priority = priority
            self.sortOrder = sortOrder
            self.assigneeId = assigneeId
            self.updatedAt = updatedAt
        }
    }

    public struct IssueRow: Equatable, Sendable {
        public let id: String
        public let identifier: String
        public let title: String
        public let statusCategory: String
        public let statusColor: String

        public init(id: String, identifier: String, title: String, statusCategory: String, statusColor: String) {
            self.id = id
            self.identifier = identifier
            self.title = title
            self.statusCategory = statusCategory
            self.statusColor = statusColor
        }
    }

    /// `count` = every matching row (the header's), `rows` = the first `max`.
    public struct List<Row: Equatable & Sendable>: Equatable, Sendable {
        public let count: Int
        public let rows: [Row]

        public init(count: Int, rows: [Row]) {
            self.count = count
            self.rows = rows
        }
    }

    private static func openIssues(_ issues: [Issue], _ statuses: [Status]) -> [(issue: Issue, status: Status)] {
        let byId = Dictionary(statuses.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return issues.compactMap { issue in
            guard let status = byId[issue.statusId], openCategories.contains(status.category) else { return nil }
            return (issue, status)
        }
    }

    private static func row(_ pair: (issue: Issue, status: Status)) -> IssueRow {
        IssueRow(
            id: pair.issue.id, identifier: pair.issue.identifier, title: pair.issue.title,
            statusCategory: pair.status.category, statusColor: pair.status.color
        )
    }

    private static func rank(_ list: [String], _ value: String) -> Int {
        list.firstIndex(of: value) ?? list.count
    }

    /// One board's open issues in its reading order: category, status
    /// sortOrder, issue sortOrder, identifier.
    public static func boardWidget(boardId: String, statuses: [Status], issues: [Issue], max: Int) -> List<IssueRow> {
        let rows = openIssues(issues.filter { $0.boardId == boardId }, statuses).sorted { a, b in
            let ca = rank(categoryOrder, a.status.category), cb = rank(categoryOrder, b.status.category)
            if ca != cb { return ca < cb }
            if a.status.sortOrder != b.status.sortOrder { return a.status.sortOrder < b.status.sortOrder }
            if a.issue.sortOrder != b.issue.sortOrder { return a.issue.sortOrder < b.issue.sortOrder }
            return a.issue.identifier < b.issue.identifier
        }
        return List(count: rows.count, rows: rows.prefix(Swift.max(0, max)).map(row))
    }

    /// The viewer's open issues in the picked teams (none = every team):
    /// priority, updatedAt desc, identifier.
    public static func myIssuesWidget(
        me: String, teamIds: [String], statuses: [Status], issues: [Issue], max: Int
    ) -> List<IssueRow> {
        let mine = issues.filter { $0.assigneeId == me && (teamIds.isEmpty || teamIds.contains($0.teamId)) }
        let rows = openIssues(mine, statuses).sorted { a, b in
            let pa = rank(priorityOrder, a.issue.priority), pb = rank(priorityOrder, b.issue.priority)
            if pa != pb { return pa < pb }
            if a.issue.updatedAt != b.issue.updatedAt { return a.issue.updatedAt > b.issue.updatedAt }
            return a.issue.identifier < b.issue.identifier
        }
        return List(count: rows.count, rows: rows.prefix(Swift.max(0, max)).map(row))
    }

    // MARK: - Needs you

    /// One `NeedsYou.Row` as far as the widget reads it.
    public struct NeedsYouInput: Codable, Equatable, Sendable {
        public let messageId: String
        public let sessionId: String
        public let rootId: String
        /// `plan` | `question` (#EXP-2776: never a PR).
        public let kind: String
        /// `plan` | `card`.
        public let opens: String
        public let title: String
        public let age: String

        public init(
            messageId: String, sessionId: String, rootId: String, kind: String, opens: String, title: String,
            age: String
        ) {
            self.messageId = messageId
            self.sessionId = sessionId
            self.rootId = rootId
            self.kind = kind
            self.opens = opens
            self.title = title
            self.age = age
        }
    }

    public struct NeedsYouRow: Equatable, Sendable {
        public let messageId: String
        public let sessionId: String
        public let rootId: String
        public let opens: String
        /// A concept icon.
        public let icon: String
        public let title: String
        public let age: String

        public init(
            messageId: String, sessionId: String, rootId: String, opens: String, icon: String, title: String,
            age: String
        ) {
            self.messageId = messageId
            self.sessionId = sessionId
            self.rootId = rootId
            self.opens = opens
            self.icon = icon
            self.title = title
            self.age = age
        }
    }

    private static let kindIcon = ["plan": Icons.plan, "question": Icons.question]

    /// THE Needs you rows (needs-you.json order), an encrypted chat's text
    /// withheld.
    public static func needsYouWidget(rows: [NeedsYouInput], sealedRootIds: [String], max: Int) -> List<NeedsYouRow> {
        let sealed = Set(sealedRootIds)
        return List(count: rows.count, rows: rows.prefix(Swift.max(0, max)).map { row in
            NeedsYouRow(
                messageId: row.messageId,
                sessionId: row.sessionId,
                rootId: row.rootId,
                opens: row.opens,
                icon: kindIcon[row.kind] ?? Icons.question,
                title: sealed.contains(row.rootId) ? Copy.sealedRow : row.title,
                age: row.age
            )
        })
    }

    /// results-tab.json's age (`ResultsTab.age`), restated so a widget's
    /// timeline re-reads it as the clock moves.
    public static func age(_ createdAtMs: Double, now: Double) -> String {
        let minutes = Int((Swift.max(0, now - createdAtMs) / 60_000).rounded(.down))
        if minutes < 1 { return "now" }
        if minutes < 60 { return "\(minutes)m" }
        let hours = minutes / 60
        if hours < 24 { return "\(hours)h" }
        return "\(hours / 24)d"
    }

    // MARK: - An app's widget (#VAPP-358)

    /// What the server says about one widget (`apps.widgets.read` `card`).
    public struct AppCard: Codable, Equatable, Sendable {
        public struct Input: Codable, Equatable, Sendable {
            /// `number` | `text`.
            public let kind: String
            public let placeholder: String?

            public init(kind: String, placeholder: String?) {
                self.kind = kind
                self.placeholder = placeholder
            }
        }

        public struct Action: Codable, Equatable, Sendable {
            public let title: String
            public let input: Input?

            public init(title: String, input: Input?) {
                self.title = title
                self.input = input
            }
        }

        public let title: String
        public let icon: String?
        public let color: String?
        /// The formatted value, nil = none yet.
        public let value: String?
        public let unit: String?
        public let label: String?
        /// The app says today is logged.
        public let done: Bool
        public let actions: [Action]

        public init(
            title: String, icon: String?, color: String?, value: String?, unit: String?, label: String?,
            done: Bool, actions: [Action]
        ) {
            self.title = title
            self.icon = icon
            self.color = color
            self.value = value
            self.unit = unit
            self.label = label
            self.done = done
            self.actions = actions
        }
    }

    public struct AppButton: Equatable, Sendable {
        public let index: Int
        public let title: String
        /// It asks for a value first.
        public let typed: Bool
        public let primary: Bool

        public init(index: Int, title: String, typed: Bool, primary: Bool) {
            self.index = index
            self.title = title
            self.typed = typed
            self.primary = primary
        }
    }

    public struct AppLayout: Equatable, Sendable {
        public let title: String
        public let icon: String?
        public let color: String?
        public let value: String
        public let label: String?
        public let buttons: [AppButton]
        public let logged: String?

        public init(
            title: String, icon: String?, color: String?, value: String, label: String?, buttons: [AppButton],
            logged: String?
        ) {
            self.title = title
            self.icon = icon
            self.color = color
            self.value = value
            self.label = label
            self.buttons = buttons
            self.logged = logged
        }
    }

    /// An app's widget at one size; `failed` = the last tap was not saved.
    public static func appWidget(_ card: AppCard, small: Bool, failed: Bool) -> AppLayout {
        let offered = card.done ? [] : Array(card.actions.prefix(small ? AppButtons.small : AppButtons.medium))
        let value = card.value.map { value in
            card.unit.flatMap { $0.isEmpty ? nil : "\(value) \($0)" } ?? value
        }
        return AppLayout(
            title: card.title,
            icon: card.icon,
            color: card.color,
            value: value ?? Copy.noValue,
            label: failed ? Copy.failed : card.label,
            buttons: offered.enumerated().map { index, action in
                AppButton(
                    index: index, title: action.title, typed: action.input != nil,
                    primary: index == offered.count - 1
                )
            },
            logged: card.done && !card.actions.isEmpty ? Copy.logged : nil
        )
    }

    // MARK: - The snapshot (app → app group → widgets)

    /// What the app writes for the widgets: the ACTIVE account's open issues,
    /// boards, teams and needs-you rows. Glyphs are asset names the app
    /// resolved (the widget carries the same imagesets, no registry).
    public struct Snapshot: Codable, Equatable, Sendable {
        public struct Board: Codable, Equatable, Sendable {
            public let id: String
            public let teamId: String
            public let name: String
            public let glyph: String
            public let color: String?
            public let sortOrder: Double

            public init(id: String, teamId: String, name: String, glyph: String, color: String?, sortOrder: Double) {
                self.id = id
                self.teamId = teamId
                self.name = name
                self.glyph = glyph
                self.color = color
                self.sortOrder = sortOrder
            }
        }

        public struct Team: Codable, Equatable, Sendable {
            public let id: String
            public let name: String

            public init(id: String, name: String) {
                self.id = id
                self.name = name
            }
        }

        public struct NeedsYouItem: Codable, Equatable, Sendable {
            public let row: NeedsYouInput
            public let createdAtMs: Double

            public init(row: NeedsYouInput, createdAtMs: Double) {
                self.row = row
                self.createdAtMs = createdAtMs
            }
        }

        /// The header and row glyphs (asset names) by concept.
        public struct Glyphs: Codable, Equatable, Sendable {
            public let myIssues: String
            public let needsYou: String
            public let plan: String
            public let question: String

            public init(myIssues: String, needsYou: String, plan: String, question: String) {
                self.myIssues = myIssues
                self.needsYou = needsYou
                self.plan = plan
                self.question = question
            }

            public func glyph(concept: String) -> String {
                switch concept {
                case Icons.plan: plan
                case Icons.myIssues: myIssues
                case Icons.needsYou: needsYou
                default: question
                }
            }
        }

        /// nil = signed out.
        public let me: String?
        public let teams: [Team]
        public let boards: [Board]
        public let statuses: [Status]
        /// Every open issue (a status in `openCategories`).
        public let issues: [Issue]
        /// A status's glyph (asset name: the category's, started by its clock).
        public let statusGlyphs: [String: String]
        public let needsYou: [NeedsYouItem]
        public let sealedRootIds: [String]
        public let glyphs: Glyphs?

        public init(
            me: String?, teams: [Team], boards: [Board], statuses: [Status], issues: [Issue],
            statusGlyphs: [String: String], needsYou: [NeedsYouItem], sealedRootIds: [String], glyphs: Glyphs?
        ) {
            self.me = me
            self.teams = teams
            self.boards = boards
            self.statuses = statuses
            self.issues = issues
            self.statusGlyphs = statusGlyphs
            self.needsYou = needsYou
            self.sealedRootIds = sealedRootIds
            self.glyphs = glyphs
        }

        public static let signedOut = Snapshot(
            me: nil, teams: [], boards: [], statuses: [], issues: [], statusGlyphs: [:], needsYou: [],
            sealedRootIds: [], glyphs: nil
        )

        /// The needs-you rows with their ages at `now`.
        public func needsYouRows(now: Date) -> [NeedsYouInput] {
            let nowMs = now.timeIntervalSince1970 * 1000
            return needsYou.map { item in
                let row = item.row
                return NeedsYouInput(
                    messageId: row.messageId, sessionId: row.sessionId, rootId: row.rootId, kind: row.kind,
                    opens: row.opens, title: row.title, age: HomeWidgets.age(item.createdAtMs, now: nowMs)
                )
            }
        }
    }

    /// #EXP-2782 (no active account): every signed-in server's snapshot in
    /// one, the home account's first. The first signed-in part's `me` is the
    /// merged viewer; another server's issues assigned to ITS viewer are
    /// re-pointed at it, so My issues lists the viewer's rows on every server.
    /// The Needs you rows keep THE order (newest first). Nothing signed in =
    /// `signedOut`.
    public static func merged(_ parts: [Snapshot]) -> Snapshot {
        let signedIn = parts.filter { $0.me != nil }
        guard let me = signedIn.first?.me else { return .signedOut }
        var statusIds = Set<String>()
        var needsYouIds = Set<String>()
        return Snapshot(
            me: me,
            teams: signedIn.flatMap(\.teams),
            boards: signedIn.flatMap(\.boards),
            statuses: signedIn.flatMap(\.statuses).filter { statusIds.insert($0.id).inserted },
            issues: signedIn.flatMap { part in
                part.issues.map { issue in
                    guard part.me != me, issue.assigneeId == part.me else { return issue }
                    return Issue(
                        id: issue.id, identifier: issue.identifier, title: issue.title, statusId: issue.statusId,
                        boardId: issue.boardId, teamId: issue.teamId, priority: issue.priority,
                        sortOrder: issue.sortOrder, assigneeId: me, updatedAt: issue.updatedAt
                    )
                }
            },
            statusGlyphs: signedIn.reduce(into: [:]) { glyphs, part in
                glyphs.merge(part.statusGlyphs) { first, _ in first }
            },
            needsYou: signedIn.flatMap(\.needsYou)
                .sorted { a, b in
                    a.createdAtMs != b.createdAtMs ? a.createdAtMs > b.createdAtMs : a.row.messageId > b.row.messageId
                }
                .filter { needsYouIds.insert($0.row.messageId).inserted },
            sealedRootIds: Array(Set(signedIn.flatMap(\.sealedRootIds))).sorted(),
            glyphs: signedIn.lazy.compactMap(\.glyphs).first
        )
    }

    /// PRIVACY: the snapshot's needs-you items with each withheld root's text
    /// already `copy.sealedRow` (#EXP-2761: the roots whose card the app could
    /// not open), so no such row's text lands in the app group (the widget's
    /// own sealing stays as a second line).
    public static func sealed(
        _ items: [Snapshot.NeedsYouItem], sealedRootIds: [String]
    ) -> [Snapshot.NeedsYouItem] {
        let sealed = Set(sealedRootIds)
        return items.map { item in
            let row = item.row
            guard sealed.contains(row.rootId) else { return item }
            return Snapshot.NeedsYouItem(
                row: NeedsYouInput(
                    messageId: row.messageId, sessionId: row.sessionId, rootId: row.rootId, kind: row.kind,
                    opens: row.opens, title: Copy.sealedRow, age: row.age
                ),
                createdAtMs: item.createdAtMs
            )
        }
    }

    private static let snapshotFile = "home-widgets.json"

    private static var snapshotURL: URL? {
        FileManager.default
            .containerURL(forSecurityApplicationGroupIdentifier: SharedAppGroup.suiteName)?
            .appendingPathComponent(snapshotFile)
    }

    /// The last snapshot the app wrote, nil = none yet (never signed in here).
    public static func readSnapshot() -> Snapshot? {
        guard let url = snapshotURL, let data = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode(Snapshot.self, from: data)
    }

    /// Writes the snapshot; false = unchanged (nothing to reload). #EXP-2761:
    /// it holds opened chat titles, so the file is readable only after the
    /// first unlock since boot (the widget reads it from then on).
    @discardableResult
    public static func writeSnapshot(_ snapshot: Snapshot) -> Bool {
        guard let url = snapshotURL else { return false }
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        guard let data = try? encoder.encode(snapshot) else { return false }
        if let old = try? Data(contentsOf: url), old == data { return false }
        return (try? data.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])) != nil
    }

    // MARK: - Taps (app-shortcuts.json OPENING: the back stack rule)

    /// The `exponential://` links the widgets open; `AppNavigator` routes them.
    public enum Links {
        public static let scheme = "exponential"
        /// needs-you.json `deepLink` (`NeedsYou.deepLink`, restated: the widget
        /// extension compiles this file alone).
        public static let card = "card"

        public static func board(_ id: String) -> URL { url("board/\(id)") }
        public static var myIssues: URL { url("my-issues") }
        public static var needsYou: URL { url("needs-you") }
        public static func issue(_ id: String) -> URL { url("issue/\(id)") }
        /// A needs-you row (#EXP-2779): THE Needs you page at ITS card
        /// (needs-you.json `deepLink`), answered there.
        public static func needsYouRow(_ row: NeedsYouRow) -> URL {
            var components = URLComponents()
            components.scheme = scheme
            components.host = "needs-you"
            components.queryItems = [URLQueryItem(name: card, value: row.messageId)]
            return components.url ?? url("needs-you")
        }
        /// inbox-route.json's app target (`InboxRoute.PushAppKeys`, restated
        /// like `card`): the app on `screen` with `params`, on the account
        /// of `userId`.
        public static let appHost = "app"
        public static let appScreen = "appScreen"
        public static let appParams = "appParams"
        public static let userId = "userId"

        public static func app(_ appId: String, screen: String?, params: [String: String], userId: String?) -> URL {
            var components = URLComponents()
            components.scheme = scheme
            components.host = appHost
            components.path = "/\(appId)"
            var items: [URLQueryItem] = []
            if let screen {
                items.append(URLQueryItem(name: appScreen, value: screen))
                if !params.isEmpty, let json = try? JSONEncoder().encode(params) {
                    items.append(URLQueryItem(name: appParams, value: String(decoding: json, as: UTF8.self)))
                }
            }
            if let userId { items.append(URLQueryItem(name: Self.userId, value: userId)) }
            if !items.isEmpty { components.queryItems = items }
            return components.url ?? url("home")
        }
        /// A signed-out widget: the app on its start screen.
        public static var app: URL { url("home") }

        private static func url(_ rest: String) -> URL {
            URL(string: "\(scheme)://\(rest)")!
        }
    }
}
