import ExpCore
import ExpUI
import Foundation
import GRDB
import SwiftUI

// #EXP-2443 (waits.json): THE "Waiting on" view on iOS (web
// `session-waits.tsx`). The rows are resolved LIVE from the synced sessions,
// PRs, issues and statuses (`Waits.view`), the sheet body + footer are ONE
// genUI surface (`Waits.surface`) painted by the app's genUI renderer like
// the CI page, and its events land here.

/// The watched subjects as the synced store has them, the sheet's own state
/// (search, Show more) and the optimistic stops.
@MainActor
@Observable
final class SessionWaitsModel {
    /// The watches + their subjects (query, expanded and now are set per read).
    private(set) var input: Waits.Input?
    var query = ""
    var expanded: [Waits.SectionKind] = []
    /// Optimistic Stop: the rows leave at once, a refusal brings them back.
    private(set) var stopped: Set<String> = []
    /// PR urls by id (a PR row opens its page).
    private(set) var pullRequestUrls: [String: String] = [:]

    /// THE view at `now` (nil = nothing waits).
    func view(now: Date) -> Waits.View? {
        guard var next = input else { return nil }
        next.watches.removeAll { stopped.contains($0.id) }
        next.query = query
        next.expanded = expanded
        next.now = (now.timeIntervalSince1970 * 1000).rounded()
        return Waits.view(next)
    }

    /// Follows the session's `watching` and every subject it names.
    func observe(deps: AppDependencies, accountId: String, sessionId: String) async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let values = ValueObservation.tracking { db in try SessionWaitsModel.fetch(db, sessionId: sessionId) }
        do {
            for try await (input, urls) in values.values(in: pool) {
                // #EXP-2744: a watched session this install does not hold
                // (an ended child) loads; its row then re-reads here.
                let watched = input?.watches.filter { $0.kind == .session }.compactMap(\.subjectId) ?? []
                if !watched.isEmpty {
                    Task { await SessionChildren.shared.ensure(accountId: accountId, ids: watched) }
                }
                self.input = input
                pullRequestUrls = urls
            }
        } catch {}
    }

    func stop(_ ids: [String]) { stopped.formUnion(ids) }
    func restore(_ ids: [String]) { stopped.subtract(ids) }

    /// A session's live state (waits.json `sessions[].state`).
    nonisolated static func state(_ row: SessionEntity) -> Waits.SessionState {
        if row.status == "ended" { return .ended }
        if row.needsInput { return .needsInput }
        return row.busy ? .working : .idle
    }

    nonisolated static func fetch(_ db: Database, sessionId: String) throws -> (Waits.Input?, [String: String]) {
        guard let row = try SessionEntity.fetchOne(db, key: sessionId) else { return (nil, [:]) }
        let watching = SessionWatching.parseList(row.watching)
        let watches = watching.compactMap { watch -> Waits.Watch? in
            guard let kind = Waits.WatchKind(rawValue: watch.kind) else { return nil }
            return Waits.Watch(
                id: watch.id, kind: kind, subjectId: watch.subjectId, label: watch.label,
                status: watch.status, at: watch.at, createdAt: watch.createdAt
            )
        }
        guard !watches.isEmpty else { return (nil, [:]) }
        func ids(_ kinds: Set<Waits.WatchKind>) -> [String] {
            Array(Set(watches.filter { kinds.contains($0.kind) }.compactMap(\.subjectId))).sorted()
        }
        let sessionIds = ids([.session])
        let prIds = ids([.prChecks, .prClosed])
        let issueIds = ids([.issueStatus])

        let sessionRows = sessionIds.isEmpty ? [] : try SessionEntity.fetchAll(db, keys: sessionIds)
        let links = sessionIds.isEmpty ? [] : try SessionIssueEntity
            .filter(sessionIds.contains(Column("session_id")))
            .fetchAll(db)
            .sorted { $0.sortOrder < $1.sortOrder }
        let allIssueIds = Array(Set(issueIds + links.map(\.issueId)))
        let issueRows = allIssueIds.isEmpty ? [] : try IssueEntity.fetchAll(db, keys: allIssueIds)
        let issuesById = Dictionary(issueRows.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var firstIssue: [String: String] = [:]
        for link in links where firstIssue[link.sessionId] == nil {
            if let identifier = issuesById[link.issueId]?.identifier { firstIssue[link.sessionId] = identifier }
        }
        let sessions = try sessionRows.map { session -> Waits.Session in
            let state = state(session)
            // The latest turn's start: what the synced row knows of when it last moved.
            let since = state == .working || state == .idle ? (session.lastTurnAt ?? session.updatedAt) : nil
            return Waits.Session(
                id: session.id, title: try SessionTree.sessionTitle(db: db, session: session),
                identifier: firstIssue[session.id], state: state, since: since
            )
        }
        let prRows = prIds.isEmpty ? [] : try PullRequestEntity.fetchAll(db, keys: prIds)
        let pullRequests = prRows.map { pr in
            Waits.PullRequest(
                id: pr.id, number: pr.number, title: pr.title ?? "",
                state: Waits.PullRequestState(rawValue: pr.state) ?? .open,
                checks: pr.checksState == "none" ? nil
                    : pr.checksState == "pending" ? .running : Waits.Checks(rawValue: pr.checksState)
            )
        }
        let issues = try issueIds.compactMap { id -> Waits.Issue? in
            guard let issue = issuesById[id] else { return nil }
            let teamId = try BoardEntity.fetchOne(db, key: issue.boardId)?.teamId
            let status = try issue.statusId.flatMap { try IssueStatusEntity.fetchOne(db, key: $0) }
                ?? teamId.flatMap { team in
                    try IssueStatusEntity
                        .filter(Column("team_id") == team && Column("builtin_key") == issue.status)
                        .fetchOne(db)
                }
            return Waits.Issue(
                id: id, identifier: issue.identifier ?? "", title: issue.title,
                status: status?.name ?? issue.status.replacingOccurrences(of: "_", with: " ").capitalized,
                category: status?.category ?? issue.status
            )
        }
        let input = Waits.Input(watches: watches, sessions: sessions, pullRequests: pullRequests, issues: issues, now: 0)
        return (input, Dictionary(prRows.map { ($0.id, $0.url) }, uniquingKeysWith: { a, _ in a }))
    }

    /// `16:30` today, else `Dec 5, 09:00`, in the viewer's own time.
    static func timeLabel(_ at: String, now: Date) -> String? {
        guard let date = DevicesList.parseIso(at) else { return nil }
        let time = date.formatted(date: .omitted, time: .shortened)
        if Calendar.current.isDate(date, inSameDayAs: now) { return time }
        return "\(date.formatted(.dateTime.month(.abbreviated).day())), \(time)"
    }

    /// The surface's options: a time row's title in local time.
    func surfaceOptions(_ view: Waits.View, now: Date, compact: Bool = false) -> Waits.SurfaceOptions {
        var times: [String: String] = [:]
        for row in view.sections.flatMap(\.rows) {
            if let at = row.at, let label = Self.timeLabel(at, now: now) { times[row.id] = label }
        }
        return Waits.SurfaceOptions(compact: compact, times: times, query: query)
    }
}

/// THE watches card's sheet (dock.json `watches` amended by waits.json): the
/// Dock sheet chrome around ONE genUI surface, its pinned footer the bulk stop.
struct SessionWaitsSheet: View {
    let row: Dock.Row
    let sessionId: String
    let view: Waits.View
    let surface: Waits.Surface
    let query: String
    let onEvent: (String, [String: CardJSON]?, [String: CardJSON]?) -> Void
    let onClose: () -> Void

    var body: some View {
        if let footer = surface.footer {
            DockSheetChrome(row: row, meta: String(view.total), onClose: onClose) {
                content
            } footer: {
                CiSurface(surfaceId: "waits-footer-\(sessionId)", tree: footer, onAction: onEvent)
            }
        } else {
            DockSheetChrome(row: row, meta: String(view.total), onClose: onClose) { content }
        }
    }

    private var content: some View {
        CiSurface(
            surfaceId: "waits-\(sessionId)", tree: surface.body, data: ["waits_search": .string(query)],
            onAction: onEvent
        )
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(Dock.TestIds.watches)
    }
}
