import ExpCore
import ExpUI
import Foundation
import GRDB
import SwiftUI

/// `#IDENTIFIER` issue-ref lookups against the local GRDB store — pill
/// resolution and the #-autocomplete (mirrors the web `IssueRefProvider`).
/// #EXP-2278 (issue-ref-menu.json): both span EVERY member team; the scope
/// names the home team, which comes first (an identifier two teams share
/// resolves to it).
enum IssueRefLookup {
    /// The team an editor's refs resolve against: the team of the
    /// issue being viewed/commented on, or of the board an issue is being
    /// created in.
    enum Scope: Sendable {
        case issue(id: String)
        case board(id: String)
        /// EXP-760 — the steering feed resolves against the SESSION's team
        /// directly: a run may be issue-less (batch, action, chat), so there
        /// is no issue or board to derive the team from.
        case team(id: String)
        /// #EXP-2079 (agent-settings.json `assistant.chatTeams`): a chat's
        /// teams, in order: the Assistant's conversation lives in a team
        /// that never syncs, so its refs read the turn's teams; an identifier
        /// found in several = the first team's.
        case teams(ids: [String])

        var cacheKey: String {
            switch self {
            case .issue(let id): return "i:\(id)"
            case .board(let id): return "b:\(id)"
            case .team(let id): return "t:\(id)"
            case .teams(let ids): return "t:\(ids.joined(separator: ","))"
            }
        }
    }

    /// Universal-link resolution (EXP-92): team SLUG + identifier → local
    /// issue id. Unlike the #-ref resolve above: no board-slug predicate
    /// (identifiers are team-unique, and the board slug in an old link goes
    /// stale when an issue moves — the web route also keys on the identifier
    /// alone).
    static func resolve(
        identifier: String,
        teamSlug: String,
        db: DatabaseManager,
        accountId: String
    ) async -> String? {
        guard let pool = try? db.pool(forAccountId: accountId) else { return nil }
        return (try? await pool.read { db -> String? in
            guard let teamId = try String.fetchOne(
                db, sql: #"SELECT "id" FROM "teams" WHERE "slug" = ? LIMIT 1"#, arguments: [teamSlug]
            ) else { return nil }
            return try issueId(identifier.uppercased(), teamId: teamId, db: db)
        }) ?? nil
    }

    /// The team's issue an identifier names: as written, else (#EXP-2767,
    /// renames.json `currentIdentifier`) under the current prefix of the
    /// team's board that held its prefix before.
    private static func issueId(_ upper: String, teamId: String, db: Database) throws -> String? {
        try aliased(upper, teamId: teamId, db: db) { identifier in
            try String.fetchOne(
                db,
                sql: """
                SELECT i.id FROM issues i
                JOIN boards p ON p.id = i.board_id
                WHERE upper(i.identifier) = ? AND p.team_id = ?
                """,
                arguments: [identifier, teamId]
            )
        }
    }

    /// #EXP-2767 (renames.json): `find` by the identifier, then by its
    /// `currentIdentifier` over the boards of `teamId` when that differs.
    static func aliased<T>(
        _ upper: String, teamId: String, db: Database, find: (String) throws -> T?
    ) throws -> T? {
        if let hit = try find(upper) { return hit }
        let boards = try BoardEntity.filter(Column("team_id") == teamId).fetchAll(db)
        let current = Renames.currentIdentifier(
            upper, boards: boards.map { Renames.PrefixHolder(prefix: $0.prefix, previousPrefixes: $0.previousPrefixes) }
        )
        return current == upper ? nil : try find(current)
    }

    /// #EXP-2270 (issue-move.json OLD LINKS): the synced issue a move retired
    /// the identifier for. `teamId` = the link's team, nil when this account
    /// is not in it.
    static func resolveMoved(
        identifier: String, teamSlug: String, teamId: String?, pool: DatabasePool
    ) async -> String? {
        (try? await pool.read { db -> String? in
            let moves = try IssueEventEntity.fetchAll(db, sql: """
            SELECT e.* FROM issue_events e
            JOIN issues i ON i.id = e.issue_id
            JOIN boards p ON p.id = i.board_id
            WHERE e.type = 'board_moved'
            """)
            return MovedIssue.issueId(teamSlug: teamSlug, teamId: teamId, identifier: identifier, events: moves)
        }) ?? nil
    }

    /// #EXP-2278 (issue-ref-menu.json): the `#` menu's pool — every member
    /// team's synced issues ranked by THE engine without a limit, plus what
    /// `arrange` needs to order and badge them.
    struct Menu: Sendable {
        /// The ranked rows, each carrying its team.
        let ranked: [IssueRefCandidate]
        /// The home team (the surface's; a chat's first), nil = none.
        let home: String?
        /// The viewer's teams, the scope's first, then sidebar order.
        let teams: [IssueRefMenu.Team]
        /// The issue being edited, which never offers itself.
        let exclude: Set<String>

        var teamIds: [String] { teams.map(\.id) }

        /// THE arrangement: exact identifier hits, the home team, the other
        /// teams (badged with their team's name), cut at `limit`.
        func arrange(_ rows: [IssueRefCandidate], query: String, limit: Int) -> [IssueRefCandidate] {
            IssueRefMenu.arrange(
                rows,
                query: query,
                teamId: home,
                teams: teams,
                limit: limit,
                identifier: \.identifier,
                rowTeamId: { $0.teamId ?? "" }
            ).map { entry in
                let row = entry.row
                return IssueRefCandidate(
                    identifier: row.identifier, title: row.title, status: row.status,
                    issueId: row.issueId, teamId: row.teamId, hint: entry.badge)
            }
        }
    }

    /// Issues offered by the #-autocomplete: the pool ranked and arranged
    /// (`menu` + `Menu.arrange`).
    static func search(
        _ query: String,
        scope: Scope,
        db: DatabaseManager,
        accountId: String,
        limit: Int = IssueSearch.defaultLimit
    ) async -> [IssueRefCandidate] {
        guard let menu = await menu(query, scope: scope, db: db, accountId: accountId) else { return [] }
        return menu.arrange(menu.ranked, query: query, limit: limit)
    }

    /// The `#` menu's pool over EVERY member team (#EXP-2278), ranked by the
    /// shared `IssueSearch` engine (EXP-892 — the ONE algorithm web, iOS,
    /// Android and desktop run: identifier before title before description,
    /// recency breaking ties, an empty query = most recent) WITHOUT a limit.
    ///
    /// The pre-pass is BOUNDED per team, and it reads no descriptions: this
    /// runs for every keystroke (off main since #PERF-5), so a team's whole
    /// issue table (bodies included) may never be materialized to answer one.
    /// SQL keeps the rows whose identifier or title holds every token, newest
    /// first, capped at [prePassCap] per team; `IssueSearch` then ranks the
    /// union with `description: nil` — so the local pass ranks on identifier
    /// and title alone, exactly what it filtered on, and body hits arrive
    /// through the server search (`issues.search`) that backs this menu.
    /// (SQLite's `LIKE` folds ASCII case only, so a capital OUTSIDE ASCII is
    /// answered by the server pass rather than this one.)
    static func menu(
        _ query: String,
        scope: Scope,
        db: DatabaseManager,
        accountId: String
    ) async -> Menu? {
        guard let pool = try? db.pool(forAccountId: accountId) else { return nil }
        let exclude: Set<String> = {
            if case .issue(let id) = scope { return [id] }
            return []
        }()
        return try? await pool.read { db -> Menu? in
            let teams = try menuTeams(for: scope, db: db)
            guard !teams.isEmpty else { return nil }
            let home = try teamIds(for: scope, db: db).first
            // The SAME tokens the engine scores with, so the filter can never
            // drop a row the ranking would have kept on those two fields.
            let tokens = IssueSearch.tokens(query)
            var rows: [Row] = []
            for team in teams {
                var sql = """
                    SELECT i.id, i.identifier, i.title, i.status, i.status_id,
                           i.created_at, i.updated_at, p.team_id
                    FROM issues i
                    JOIN boards p ON p.id = i.board_id
                    WHERE p.team_id = ?
                    """
                // Every bound value is a string, so the array stays concrete and
                // `StatementArguments` takes it without an existential dance.
                var arguments: [String] = [team.id]
                for token in tokens {
                    sql += "\n  AND (i.identifier LIKE ? ESCAPE '\\' OR i.title LIKE ? ESCAPE '\\')"
                    let like = "%\(escapedForLike(token))%"
                    arguments.append(like)
                    arguments.append(like)
                }
                // An empty query is the menu's "recent work" list, which the engine
                // orders by CREATION — cap the same column it will sort on.
                sql += tokens.isEmpty
                    ? "\nORDER BY i.created_at DESC\nLIMIT \(prePassCap)"
                    : "\nORDER BY i.updated_at DESC\nLIMIT \(prePassCap)"
                rows += try Row.fetchAll(db, sql: sql, arguments: StatementArguments(arguments))
            }
            let ranked = IssueSearch.rank(
                rows,
                query: query,
                limit: Int.max,
                exclude: exclude,
                projection: { row in
                    let identifier: String? = row["identifier"]
                    let createdAt: String? = row["created_at"]
                    let updatedAt: String? = row["updated_at"]
                    return IssueSearch.Row(
                        id: row["id"],
                        identifier: identifier ?? "",
                        title: row["title"],
                        description: nil,
                        createdAt: createdAt,
                        updatedAt: updatedAt,
                        // EXP-922: the anchor the row already selects, so the
                        // `#` menu lists undone work first.
                        status: row["status"]
                    )
                }
            )
            // EXP-581: the candidate row leads with the issue's status glyph
            // (web/Android parity), resolved in the SAME read as the search.
            // #EXP-2079/#EXP-2278: against the ISSUE's own team's statuses.
            var statuses: [String: [ResolvedIssueStatus]] = [:]
            let candidates: [IssueRefCandidate] = try ranked.compactMap { row in
                guard let identifier: String = row["identifier"] else { return nil }
                let statusId: String? = row["status_id"]
                let anchor: String? = row["status"]
                let teamId: String = row["team_id"]
                if statuses[teamId] == nil {
                    statuses[teamId] = try TeamStatusMemo.statuses(teamId: teamId, db: db)
                }
                return IssueRefCandidate(
                    identifier: identifier,
                    title: row["title"],
                    status: IssueStatusResolver.resolve(statusId: statusId, anchor: anchor, team: statuses[teamId] ?? []),
                    issueId: row["id"],
                    teamId: teamId
                )
            }
            return Menu(ranked: candidates, home: home, teams: teams, exclude: exclude)
        } ?? nil
    }

    /// #EXP-2278: the teams the `#` menu and the pills read: the scope's
    /// teams first (in order), then every other member team in sidebar order.
    /// A scope team not synced (yet) still lists, under an empty name.
    private static func menuTeams(for scope: Scope, db: Database) throws -> [IssueRefMenu.Team] {
        let members = TeamGroups.ordered(try TeamEntity.fetchAll(db))
        let names = Dictionary(members.map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a })
        var seen = Set<String>()
        var teams: [IssueRefMenu.Team] = []
        for id in try teamIds(for: scope, db: db) + members.map(\.id) where seen.insert(id).inserted {
            teams.append(IssueRefMenu.Team(id: id, name: names[id] ?? ""))
        }
        return teams
    }

    /// How many rows the local `#`-menu pass ever materializes.
    private static let prePassCap = 300

    /// A token as a SQL `LIKE` operand: `\`, `%` and `_` are literal here, so
    /// each one is escaped for the `ESCAPE '\'` the query declares.
    private static func escapedForLike(_ token: String) -> String {
        var out = ""
        for character in token {
            if character == "\\" || character == "%" || character == "_" { out.append("\\") }
            out.append(character)
        }
        return out
    }

    /// EXP-892: the server's full-text hits (`issues.search` — title +
    /// description + COMMENT bodies) turned into renderable `#`-menu rows, in
    /// ONE read: a hit whose id is already synced renders the local row (its
    /// live title + precise status), an unsynced one renders from the hit's own
    /// fields with its anchor status resolved against its board's team.
    /// Keyed by issue id, which is what `IssueSearch.mergeServerHits` resolves.
    /// #EXP-2278: the hits span every member team, so each row resolves its
    /// team through its board; a hit whose board is not synced is left out.
    static func candidates(
        for hits: [SearchIssueHit],
        db: DatabaseManager,
        accountId: String
    ) async -> [String: IssueRefCandidate] {
        guard !hits.isEmpty, let pool = try? db.pool(forAccountId: accountId) else { return [:] }
        let ids = hits.map(\.id)
        let boardIds = Array(Set(hits.map(\.boardId)))
        return (try? await pool.read { db -> [String: IssueRefCandidate] in
            let local = try IssueEntity.filter(ids.contains(Column("id"))).fetchAll(db)
            let byId = Dictionary(local.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
            let boards = try BoardEntity.filter((boardIds + local.map(\.boardId)).contains(Column("id"))).fetchAll(db)
            let teamOf = Dictionary(boards.map { ($0.id, $0.teamId) }, uniquingKeysWith: { a, _ in a })
            var statuses: [String: [ResolvedIssueStatus]] = [:]
            func team(_ teamId: String) throws -> [ResolvedIssueStatus] {
                if let hit = statuses[teamId] { return hit }
                let resolved = try TeamStatusMemo.statuses(teamId: teamId, db: db)
                statuses[teamId] = resolved
                return resolved
            }
            var table: [String: IssueRefCandidate] = [:]
            for hit in hits {
                if let row = byId[hit.id], let identifier = row.identifier, let teamId = teamOf[row.boardId] {
                    table[hit.id] = IssueRefCandidate(
                        identifier: identifier,
                        title: row.title,
                        status: IssueStatusResolver.resolve(
                            statusId: row.statusId, anchor: row.status, team: try team(teamId)),
                        issueId: row.id,
                        teamId: teamId
                    )
                } else if let teamId = teamOf[hit.boardId] {
                    table[hit.id] = IssueRefCandidate(
                        identifier: hit.identifier,
                        title: hit.title,
                        status: IssueStatusResolver.resolve(
                            statusId: nil, anchor: hit.status, team: try team(teamId)),
                        issueId: hit.id,
                        teamId: teamId
                    )
                }
            }
            return table
        }) ?? [:]
    }

    /// Both halves of a chip (id + title, and the status glyph) in ONE read,
    /// off the caller's thread (#PERF-5: `IssueRefChipCache` loads its misses
    /// here; the decoration pass runs on every keystroke).
    static func loadChip(
        _ identifier: String,
        scope: Scope,
        db: DatabaseManager,
        accountId: String
    ) async -> Chip? {
        guard let pool = try? db.pool(forAccountId: accountId) else { return nil }
        return (try? await pool.read { db in try fetchChip(identifier, scope: scope, db: db) }) ?? nil
    }

    private static func fetchChip(_ identifier: String, scope: Scope, db: Database) throws -> Chip? {
        // #EXP-2079/#EXP-2278 (issue-ref-menu.json): a pill resolves in
        // every member team; an identifier found in several = the scope's
        // team first, then sidebar order.
        var found: (row: Row, teamId: String)?
        for teamId in try menuTeams(for: scope, db: db).map(\.id) {
            // #EXP-2767: a previous prefix reads as its board's current one.
            guard let row = try aliased(identifier.uppercased(), teamId: teamId, db: db, find: { ident in
                try Row.fetchOne(
                    db,
                    sql: """
                    SELECT i.id, i.identifier, i.title, i.status, i.status_id FROM issues i
                    JOIN boards p ON p.id = i.board_id
                    WHERE upper(i.identifier) = ? AND p.team_id = ?
                    """,
                    arguments: [ident, teamId]
                )
            }) else { continue }
            found = (row, teamId)
            break
        }
        guard let (row, teamId) = found else { return nil }
        // The chip paints the issue's status glyph over its `#` (EXP-423),
        // so the team's statuses come out of the SAME read — one round trip
        // per token, as before. EXP-1358: the team's resolved rows are
        // memoised for the span of one chip pass (every token of a pass
        // used to re-fetch and re-sort them).
        let team = try TeamStatusMemo.statuses(teamId: teamId, db: db)
        let statusId: String? = row["status_id"]
        let anchor: String? = row["status"]
        let status = IssueStatusResolver.resolve(
            statusId: statusId,
            anchor: anchor,
            team: team
        )
        let ident: String? = row["identifier"]
        return Chip(
            issueId: row["id"], identifier: ident?.uppercased() ?? identifier.uppercased(), title: row["title"],
            status: status, teamId: teamId
        )
    }

    struct Chip: Equatable, Sendable {
        let issueId: String
        /// The issue's identifier today (#EXP-2767: a ref under a previous
        /// prefix chips under the current one).
        let identifier: String
        let title: String
        let status: ResolvedIssueStatus
        /// The issue's own team (#EXP-2079: a chat's refs read several).
        let teamId: String
    }

    private static func teamIds(for scope: Scope, db: Database) throws -> [String] {
        if case .teams(let ids) = scope { return ids }
        return try teamId(for: scope, db: db).map { [$0] } ?? []
    }

    private static func teamId(for scope: Scope, db: Database) throws -> String? {
        switch scope {
        case .issue(let id):
            return try String.fetchOne(
                db,
                sql: """
                SELECT p.team_id FROM issues i
                JOIN boards p ON p.id = i.board_id
                WHERE i.id = ?
                """,
                arguments: [id]
            )
        case .board(let id):
            return try String.fetchOne(
                db,
                sql: "SELECT team_id FROM boards WHERE id = ?",
                arguments: [id]
            )
        case .team(let id):
            return id
        case .teams(let ids):
            return ids.first
        }
    }
}

/// Short-TTL memo in front of `IssueRefLookup.loadChip`, because the chip
/// decoration pass re-resolves every token on every keystroke (EXP-322).
/// Caching MISSES is what matters most: typing `#E`, `#EX`, `#EXP` is a run of
/// unresolvable lookups. The TTL keeps a newly-synced issue at most a few
/// seconds away from chipping.
@MainActor
enum IssueRefChipCache {
    private struct Key: Hashable, Sendable {
        let scope: String
        let identifier: String
    }

    private static let memo = StoreMemo<Key, IssueRefLookup.Chip>()

    /// #PERF-5: memory only, never a read on the caller's thread: an unknown
    /// or stale chip loads off main, and when the answer changes the read-only
    /// Markdown re-parses and the editors re-run their chip pass
    /// (`StoreMemoLoads`), so the token chips a moment after it is typed.
    static func chip(
        _ identifier: String,
        scope: IssueRefLookup.Scope,
        db: DatabaseManager,
        accountId: String
    ) -> IssueRefLookup.Chip? {
        memo.peek(Key(scope: scope.cacheKey, identifier: identifier.uppercased())) {
            await IssueRefLookup.loadChip(identifier, scope: scope, db: db, accountId: accountId)
        }
    }

    /// The chip's status as the render info `IssueRefs` decorates with, so every
    /// editor site stays a one-liner and shares this memo with the id/title
    /// resolvers. The 5s TTL bounds only how stale a RE-RUN decoration pass can
    /// read — no pass is TRIGGERED by a referenced issue's status change, so a
    /// painted glyph stays as-is until the user edits the text or the view
    /// reloads (unlike desktop, whose EXP-423 collection observers re-decorate
    /// live; the iOS half is a follow-up needing Mac-side verification).
    ///
    /// One info instance per distinct status, deliberately: the decoration
    /// pass's `changed` flag compares attribute values, and while
    /// `IssueRefStatusInfo` compares by field, its `PlatformColor` came out of a
    /// SwiftUI `Color` bridge whose equality is not something to bet the "does
    /// the editor rewrite its storage on every keystroke" question on.
    static func statusInfo(
        _ identifier: String,
        scope: IssueRefLookup.Scope,
        db: DatabaseManager,
        accountId: String
    ) -> IssueRefStatusInfo? {
        guard let status = chip(identifier, scope: scope, db: db, accountId: accountId)?.status else {
            return nil
        }
        if let hit = statusInfos[status] { return hit }
        let info = IssueRefStatusInfo(iconName: status.iconName, color: PlatformColor(status.color))
        // A team has 7 builtins plus its customs; the cap is a leak guard, not
        // an eviction policy.
        if statusInfos.count >= 128 { statusInfos.removeAll(keepingCapacity: true) }
        statusInfos[status] = info
        return info
    }

    private static var statusInfos: [ResolvedIssueStatus: IssueRefStatusInfo] = [:]
}


/// EXP-1358: a team's resolved status rows, kept across the chip lookups of
/// ONE decoration pass. Pool-thread safe: the lookups run inside `pool.read`.
///
/// EXP-1358 review: the TTL is the chip pass's own debounce, not a wall-clock
/// grace — the memo is keyed by team only and process-global, so anything
/// longer kept painting a status renamed / recoloured / reordered in team
/// settings onto `#EXP-n` chips for the rest of a typing burst. One pass's
/// tokens resolve well inside the window; the next pass re-reads the rows.
enum TeamStatusMemo {
    private struct Entry {
        let statuses: [ResolvedIssueStatus]
        let at: Date
    }

    private nonisolated(unsafe) static var entries: [String: Entry] = [:]
    private static let lock = NSLock()
    private static let ttl: TimeInterval = BlockTextEditor.Coordinator.chipPassDebounce

    static func statuses(teamId: String, db: Database) throws -> [ResolvedIssueStatus] {
        let now = Date()
        lock.lock()
        if let hit = entries[teamId], now.timeIntervalSince(hit.at) < ttl {
            lock.unlock()
            return hit.statuses
        }
        lock.unlock()
        let rows = try IssueStatusEntity
            .filter(Column("team_id") == teamId)
            .fetchAll(db)
        let resolved = IssueStatusResolver.teamStatusesOrFallback(rows)
        lock.lock()
        if entries.count > 64 { entries.removeAll(keepingCapacity: true) }
        entries[teamId] = Entry(statuses: resolved, at: now)
        lock.unlock()
        return resolved
    }
}
