import ExpCore
import ExpUI
import Foundation

/// EXP-892 — the `#` autocomplete's server half, for every host that can go
/// async. The local half (`IssueRefLookup.search` ranks the synced rows with
/// the shared `IssueSearch` engine) reads off the main thread since #PERF-5
/// and lands a moment after the keystroke; this debounces
/// an `issues.search` over every member team (#EXP-2278, `teamIds`) on the
/// same query — full text over titles, descriptions AND comment bodies, which
/// the local rows cannot answer — and hands the merged list back to the editor.
///
/// The merge is the shared one (`IssueSearch.mergeServerHits`): local order
/// first, then hits not already listed in the server's relevance order, deduped
/// by issue id, uncut; then THE arrangement (issue-ref-menu.json: exact
/// identifier hits, the home team, the other teams) cuts at the limit. A hit whose id is local renders the
/// LOCAL row (live title, precise status); an unsynced one renders from the
/// hit's own fields.
///
/// A response is applied only while the menu still shows the query it answered
/// (`IssueEditorModel.activeIssueRefQuery`), so a slow round trip can never
/// repaint a newer keystroke's menu.
@MainActor
final class IssueRefAugmentor {
    /// SLOP-28 (EXP-1259 D4): the `#` search list takes the engine's DEFAULT
    /// limit, local + server hits — the old 8-row typeahead cap is gone.
    static let limit = IssueSearch.defaultLimit
    /// Coalesces keystrokes, same as the Search tab's debounce.
    private static let debounce: UInt64 = 250_000_000

    private let scope: IssueRefLookup.Scope
    private let db: DatabaseManager
    private let accountId: String
    private let issuesApi: IssuesApi
    private var task: Task<Void, Never>?
    private var localTask: Task<Void, Never>?
    /// The query whose local rows are loading or shown, and the one whose
    /// merged rows are shown (local rows never replace those).
    private var localQuery: String?
    private var mergedQuery: String?
    private weak var editor: IssueEditorModel?

    init(
        scope: IssueRefLookup.Scope,
        db: DatabaseManager,
        accountId: String,
        issuesApi: IssuesApi
    ) {
        self.scope = scope
        self.db = db
        self.accountId = accountId
        self.issuesApi = issuesApi
    }

    /// Point an editor's `#` typeahead at this scope: the instant local ranking
    /// plus the debounced server augmentation.
    func attach(to editor: IssueEditorModel) {
        self.editor = editor
        let scope = scope
        let db = db
        let accountId = accountId
        // #PERF-5: never a read on the main thread; the rows on screen stay
        // until this query's local rows land.
        editor.issueRefSearch = { [weak self, weak editor] query in
            self?.loadLocal(query)
            return editor?.issueRefCandidates ?? []
        }
        editor.issueRefLocalSearch = { query in
            await IssueRefLookup.search(
                query, scope: scope, db: db, accountId: accountId, limit: Self.limit)
        }
        editor.onIssueRefQuery = { [weak self] query in self?.queryChanged(query) }
        // SLOP-28: the `#` sheet's server half — the same merge, awaited.
        editor.issueRefRemoteSearch = { [weak self] query in
            await self?.merged(query) ?? []
        }
    }

    /// The local ranking spliced with the team's full-text hits for `query`
    /// (the local rows alone when the server has nothing to add).
    func merged(_ query: String) async -> [IssueRefCandidate] {
        guard let menu = await IssueRefLookup.menu(query, scope: scope, db: db, accountId: accountId)
        else { return [] }
        guard !IssueSearch.normalizeQuery(query).isEmpty,
              let found = await serverHits(query, menu: menu), !found.hits.isEmpty
        else { return menu.arrange(menu.ranked, query: query, limit: Self.limit) }
        return mergeHits(found, menu: menu, query: query)
    }

    /// The server's hits with their renderable rows: ONE `issues.search`
    /// over every member team (#EXP-2278); nil = no team, or the ask failed.
    private func serverHits(
        _ query: String, menu: IssueRefLookup.Menu
    ) async -> (hits: [SearchIssueHit], table: [String: IssueRefCandidate])? {
        guard !menu.teamIds.isEmpty,
              let hits = try? await issuesApi.search(
                accountId: accountId, teamIds: menu.teamIds, query: query, limit: Self.limit)
        else { return nil }
        let table = await IssueRefLookup.candidates(for: hits, db: db, accountId: accountId)
        return (hits, table)
    }

    private func loadLocal(_ query: String) {
        // A fresh token (no query on screen yet) always loads.
        guard query != localQuery || editor?.activeIssueRefQuery == nil else { return }
        localQuery = query
        mergedQuery = nil
        localTask?.cancel()
        let (scope, db, accountId) = (scope, db, accountId)
        localTask = Task { [weak self] in
            let local = await IssueRefLookup.search(
                query, scope: scope, db: db, accountId: accountId, limit: Self.limit)
            guard !Task.isCancelled, let self, self.mergedQuery != query else { return }
            self.editor?.offerIssueRefCandidates(local, for: query)
        }
    }

    private func queryChanged(_ query: String) {
        task?.cancel()
        task = nil
        // An empty `#` offers recent work; there is nothing to full-text search.
        guard !IssueSearch.normalizeQuery(query).isEmpty else { return }
        task = Task { [weak self] in
            try? await Task.sleep(nanoseconds: Self.debounce)
            guard !Task.isCancelled, let self else { return }
            guard let menu = await IssueRefLookup.menu(
                query, scope: self.scope, db: self.db, accountId: self.accountId),
                let found = await self.serverHits(query, menu: menu) else { return }
            guard !Task.isCancelled, !found.hits.isEmpty else { return }
            self.apply(found, menu: menu, for: query)
        }
    }

    private func apply(
        _ hits: (hits: [SearchIssueHit], table: [String: IssueRefCandidate]),
        menu: IssueRefLookup.Menu,
        for query: String
    ) {
        guard let editor, editor.activeIssueRefQuery == query else { return }
        let merged = mergeHits(hits, menu: menu, query: query)
        guard !Task.isCancelled else { return }
        mergedQuery = query
        editor.offerIssueRefCandidates(merged, for: query)
    }

    private func mergeHits(
        _ found: (hits: [SearchIssueHit], table: [String: IssueRefCandidate]),
        menu: IssueRefLookup.Menu,
        query: String
    ) -> [IssueRefCandidate] {
        let (hits, table) = found
        // The whole pool merges uncut; the arrangement cuts. The issue being
        // edited never offers itself — on either half.
        let merged = IssueSearch.mergeServerHits(
            local: menu.ranked,
            hits: hits,
            limit: Int.max,
            exclude: menu.exclude,
            // A locally ranked candidate always carries its row id; the
            // identifier fallback keeps hand-built candidates (tests, hosts
            // without a store read) merge-safe.
            localId: { $0.issueId ?? $0.identifier },
            hitId: { $0.id },
            resolve: { table[$0.id] }
        )
        return menu.arrange(merged, query: query, limit: Self.limit)
    }
}
