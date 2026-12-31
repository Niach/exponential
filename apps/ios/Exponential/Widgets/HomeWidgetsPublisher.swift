import ExpCore
import ExpUI
import Foundation
import GRDB
import OSLog
import SwiftUI
import UIKit
import WidgetKit

private let logger = Logger(subsystem: "at.exponential", category: "HomeWidgets")

/// #EXP-1830 (home-widgets.json DATA): keeps the home screen widgets'
/// snapshot current. #EXP-2782 (no active account): one observation per
/// signed-in account of its teams, boards, statuses and open issues
/// (throttled: an issue row moves often), plus the Needs you rows each
/// account's session lists fold (`follow`); every change writes the accounts'
/// snapshots merged (`HomeWidgets.merged`, the home account first) into the
/// app group and reloads the timelines. Signed out = the signed-out snapshot.
/// #EXP-2761 (Danny 2026-12-13): the rows carry their OPENED titles; only a
/// card this install could not open reads `copy.sealedRow`. The file is
/// readable after the first unlock only, and no title is ever logged.
@MainActor
final class HomeWidgetsPublisher {
    static let shared = HomeWidgetsPublisher()

    private static let throttle: Duration = .seconds(2)

    /// One signed-in account's half of the snapshot.
    private struct Bound {
        let userId: String?
        let task: Task<Void, Never>
        /// #VAPP-358: its apps' records changed: the app widgets reload.
        let records: Task<Void, Never>
        var lists: Lists?
        /// The Needs you rows its session lists last pushed.
        var needsYou: [HomeWidgets.Snapshot.NeedsYouItem] = []
        /// The roots of the rows whose card this install could not open.
        var lockedRootIds: [String] = []
    }

    private var bound: [String: Bound] = [:]
    /// The accounts in the snapshot's order (the home account first).
    private var order: [String] = []

    /// Reconcile with the auth state (call when the accounts may have changed).
    func refresh(auth: AuthRepository, db: DatabaseManager) {
        let signedIn = auth.signedInHomeFirst
        order = signedIn.map(\.id)
        for (accountId, kept) in bound where !signedIn.contains(where: { $0.id == accountId && $0.userId == kept.userId }) {
            kept.task.cancel()
            kept.records.cancel()
            bound[accountId] = nil
        }
        for account in signedIn where bound[account.id] == nil {
            guard let reads = try? db.sharedReads(forAccountId: account.id) else { continue }
            let accountId = account.id
            // #ERR-26: read at most once per `throttle` (a sleep in this loop
            // would not bound GRDB's fetches: they ran on every write).
            let read = reads.shared("homeWidgets", tables: Self.tables, minInterval: Self.throttle) { writer in
                try await writer.read { try Self.read($0) }
            }
            let task = Task { @MainActor [weak self] in
                for await lists in read.values() {
                    guard let self, self.bound[accountId] != nil else { return }
                    self.bound[accountId]?.lists = lists
                    self.write()
                }
            }
            let stamps = reads.shared("homeWidgetRecords", tables: ["app_records"], minInterval: Self.throttle) { writer in
                try await writer.read { try Self.recordStamps($0) }
            }
            let records = Task { @MainActor in
                for await _ in stamps.values() { Self.reloadApps() }
            }
            bound[accountId] = Bound(userId: account.userId, task: task, records: records)
        }
        // #VAPP-358: no card of a signed-out account stays; its widget says so.
        AppWidgets.Store().keep(accountIds: Set(order))
        Self.reloadApps()
        write()
    }

    /// #EXP-2761: keeps an account's Needs you rows current off its session
    /// lists' own read (every sync landing, and the minute: a stuck PR row
    /// follows the clock), never the navigator's redraws, until cancelled.
    func follow(_ lists: SessionListsModel, me: String?, accountId: String) async {
        while !Task.isCancelled {
            let (changed, signal) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
            let (rows, locked) = withObservationTracking {
                (lists.needsYou(me: me, now: Date()), lists.lockedWaitIds)
            } onChange: {
                signal.yield()
            }
            setNeedsYou(rows, lockedWaitIds: locked, accountId: accountId)
            let minute = Task {
                try? await Task.sleep(for: .seconds(60))
                signal.yield()
            }
            for await _ in changed { break }
            minute.cancel()
        }
    }

    /// THE Needs you rows of `accountId` (every team), newest first; a row
    /// whose card is in `lockedWaitIds` is withheld.
    func setNeedsYou(_ rows: [NeedsYou.Row], lockedWaitIds: Set<String>, accountId: String) {
        let (items, locked) = Self.needsYouItems(rows, lockedWaitIds: lockedWaitIds)
        guard let current = bound[accountId], items != current.needsYou || locked != current.lockedRootIds else { return }
        bound[accountId]?.needsYou = items
        bound[accountId]?.lockedRootIds = locked
        write()
    }

    /// The snapshot's Needs you items (their OPENED titles) and the roots of
    /// the rows whose card is in `lockedWaitIds`.
    nonisolated static func needsYouItems(
        _ rows: [NeedsYou.Row], lockedWaitIds: Set<String>
    ) -> (items: [HomeWidgets.Snapshot.NeedsYouItem], lockedRootIds: [String]) {
        let items = rows.map { row in
            HomeWidgets.Snapshot.NeedsYouItem(
                row: HomeWidgets.NeedsYouInput(
                    messageId: row.messageId, sessionId: row.sessionId, rootId: row.rootId,
                    // The widget reads the age off `createdAtMs` as its clock moves.
                    kind: row.kind.rawValue, opens: row.opens.rawValue, title: row.title, age: ""
                ),
                createdAtMs: SessionTree.ms(row.createdAt) ?? 0
            )
        }
        let locked = Set(rows.filter { lockedWaitIds.contains($0.messageId) }.map(\.rootId)).sorted()
        return (items, locked)
    }

    private func write() {
        let snapshot: HomeWidgets.Snapshot
        if bound.isEmpty {
            snapshot = .signedOut
        } else {
            var parts: [HomeWidgets.Snapshot] = []
            for accountId in order {
                guard let part = bound[accountId] else { continue }
                // Bound, first read not landed: keep what the widgets show.
                guard let me = part.userId, let lists = part.lists else { return }
                parts.append(HomeWidgets.Snapshot(
                    me: me,
                    teams: lists.teams,
                    boards: lists.boards,
                    statuses: lists.statuses,
                    issues: lists.issues,
                    statusGlyphs: lists.statusGlyphs,
                    needsYou: HomeWidgets.sealed(part.needsYou, sealedRootIds: part.lockedRootIds),
                    sealedRootIds: part.lockedRootIds,
                    glyphs: Self.glyphs
                ))
            }
            snapshot = HomeWidgets.merged(parts)
        }
        if HomeWidgets.writeSnapshot(snapshot) {
            // An app's widget asks the server: only its own changes reload it.
            for kind in HomeWidgets.Kind.allCases where kind != .app {
                WidgetCenter.shared.reloadTimelines(ofKind: kind.rawValue)
            }
        }
    }

    /// #VAPP-358: the app widgets read their cards again.
    static func reloadApps() {
        WidgetCenter.shared.reloadTimelines(ofKind: HomeWidgets.Kind.app.rawValue)
    }

    /// Per app how many records and the newest change: what a widget's value
    /// can move with.
    nonisolated private static func recordStamps(_ db: Database) throws -> [String: String] {
        let rows = try Row.fetchAll(
            db, sql: "SELECT app_id, COUNT(*) AS n, MAX(updated_at) AS at FROM app_records GROUP BY app_id"
        )
        return Dictionary(uniqueKeysWithValues: rows.map { row in
            let appId: String = row["app_id"], n: Int = row["n"], at: String? = row["at"]
            return (appId, "\(n) \(at ?? "")")
        })
    }

    private static let glyphs = HomeWidgets.Snapshot.Glyphs(
        myIssues: asset(HomeWidgets.Icons.myIssues),
        needsYou: asset(HomeWidgets.Icons.needsYou),
        plan: asset(HomeWidgets.Icons.plan),
        question: asset(HomeWidgets.Icons.question)
    )

    nonisolated private static func asset(_ concept: String) -> String {
        AppIcons.assetName(AppIcons.concepts[concept] ?? concept) ?? ""
    }

    // MARK: - The account's lists

    private struct Lists: Equatable, Sendable {
        let teams: [HomeWidgets.Snapshot.Team]
        let boards: [HomeWidgets.Snapshot.Board]
        let statuses: [HomeWidgets.Status]
        let issues: [HomeWidgets.Issue]
        let statusGlyphs: [String: String]
    }

    nonisolated private static let tables = ["teams", "boards", "issue_statuses", "issues"]

    nonisolated private static func read(_ db: Database) throws -> Lists {
        let teams = try TeamEntity.fetchAll(db)
        let boards = try BoardEntity.fetchAll(db)
        let statusRows = try IssueStatusEntity.fetchAll(db)
        // #ERR-26: a widget row never draws the description.
        let issues = try IssueEntity.withoutDescription(db).fetchAll(db)
        let boardTeam = Dictionary(boards.map { ($0.id, $0.teamId) }, uniquingKeysWith: { first, _ in first })
        let rowsByTeam = Dictionary(grouping: statusRows, by: \.teamId)
        let sortOrders = Dictionary(statusRows.map { ($0.id, $0.sortOrder ?? 0) }, uniquingKeysWith: { first, _ in first })
        var teamStatuses: [String: [ResolvedIssueStatus]] = [:]
        func resolvedTeam(_ teamId: String) -> [ResolvedIssueStatus] {
            if let cached = teamStatuses[teamId] { return cached }
            let resolved = IssueStatusResolver.teamStatusesOrFallback(rowsByTeam[teamId] ?? [])
            teamStatuses[teamId] = resolved
            return resolved
        }
        var statuses: [String: HomeWidgets.Status] = [:]
        var glyphs: [String: String] = [:]
        var open: [HomeWidgets.Issue] = []
        for issue in issues {
            guard let teamId = boardTeam[issue.boardId] else { continue }
            let team = resolvedTeam(teamId)
            let status = IssueStatusResolver.resolve(issue, team: team)
            guard HomeWidgets.openCategories.contains(status.category.rawValue) else { continue }
            if statuses[status.id] == nil {
                statuses[status.id] = HomeWidgets.Status(
                    id: status.id,
                    category: status.category.rawValue,
                    color: hex(status.color),
                    sortOrder: status.rowId.flatMap { sortOrders[$0] }
                        ?? Double(team.firstIndex { $0.id == status.id } ?? 0)
                )
                glyphs[status.id] = AppIcons.assetName(status.iconName) ?? ""
            }
            open.append(HomeWidgets.Issue(
                id: issue.id,
                identifier: issue.identifier ?? "",
                title: issue.title,
                statusId: status.id,
                boardId: issue.boardId,
                teamId: teamId,
                priority: issue.priority,
                sortOrder: issue.sortOrder ?? 0,
                assigneeId: issue.assigneeId,
                updatedAt: issue.updatedAt
            ))
        }
        return Lists(
            teams: teams.map { HomeWidgets.Snapshot.Team(id: $0.id, name: $0.name) },
            boards: boards.map { board in
                HomeWidgets.Snapshot.Board(
                    id: board.id,
                    teamId: board.teamId,
                    name: board.name,
                    glyph: AppIcons.assetName(BoardTypeDisplay.iconName(for: board)) ?? "",
                    color: board.color,
                    sortOrder: board.sortOrder ?? 0
                )
            },
            statuses: statuses.values.sorted { $0.id < $1.id },
            issues: open,
            statusGlyphs: glyphs
        )
    }

    /// The status colour as the issue rows draw it (builtins = the tokens).
    nonisolated private static func hex(_ color: Color) -> String {
        var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
        // The widgets keep the dark look.
        UIColor(color).resolvedColor(with: UITraitCollection(userInterfaceStyle: .dark)).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        func byte(_ value: CGFloat) -> Int { Int((min(max(value, 0), 1) * 255).rounded()) }
        return String(format: "#%02X%02X%02X", byte(red), byte(green), byte(blue))
    }
}
