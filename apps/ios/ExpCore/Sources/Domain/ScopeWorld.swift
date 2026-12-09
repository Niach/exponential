import Foundation
import GRDB

/// #EXP-2263: the app's synced rows as THE ScopePicker's `world`
/// (scope-picker.json): the member teams in sidebar order, their boards in
/// sidebar order, the team repositories and the viewer's own activity per
/// team (`lastActivityAt`: the newest of their issues and sessions).
public enum ScopeWorld {
    public static func world(
        teams: [TeamEntity],
        boards: [BoardEntity],
        repositories: [RepositoryEntity] = [],
        activity: [String: String] = [:],
        issues: [ScopePicker.Issue] = []
    ) -> ScopePicker.World {
        let ordered = TeamGroups.ordered(teams)
        let rows = ordered.flatMap { team in
            BoardOrder.sorted(boards.filter { $0.teamId == team.id }).enumerated().map { index, board in
                ScopePicker.Board(
                    id: board.id, teamId: board.teamId, name: board.name, prefix: board.prefix,
                    sortOrder: Double(index), icon: board.icon, repositoryId: board.repositoryId, color: board.color
                )
            }
        }
        return ScopePicker.World(
            teams: ordered.map { ScopePicker.Team(id: $0.id, name: $0.name, lastActivityAt: activity[$0.id]) },
            boards: rows,
            repositories: repositories.map { ScopePicker.Repository(id: $0.id, teamId: $0.teamId, fullName: $0.fullName) },
            issues: issues
        )
    }

    /// The viewer's newest own activity per team: the issues they created
    /// (last touched) and the sessions they started (last turn).
    public static func activity(_ db: Database, userId: String?) throws -> [String: String] {
        guard let userId, !userId.isEmpty else { return [:] }
        let rows = try Row.fetchAll(db, sql: """
            SELECT team_id, MAX(at) AS at FROM (
                SELECT b.team_id AS team_id, i.updated_at AS at FROM issues i
                JOIN boards b ON b.id = i.board_id WHERE i.creator_id = ?
                UNION ALL
                SELECT team_id, COALESCE(last_turn_at, started_at, created_at) AS at FROM sessions WHERE user_id = ?
            ) GROUP BY team_id
            """, arguments: [userId, userId])
        var out: [String: String] = [:]
        for row in rows {
            if let team: String = row["team_id"], let at: String = row["at"] { out[team] = at }
        }
        return out
    }

    /// #EXP-2275 (`cue:issue`): the synced issues a text's refs name
    /// (identifier case-insensitive).
    public static func issues(_ db: Database, identifiers: [String]) throws -> [ScopePicker.Issue] {
        let wanted = Array(Set(identifiers.map { $0.uppercased() }))
        guard !wanted.isEmpty else { return [] }
        let marks = Array(repeating: "?", count: wanted.count).joined(separator: ",")
        let rows = try Row.fetchAll(
            db, sql: "SELECT identifier, board_id FROM issues WHERE UPPER(identifier) IN (\(marks))",
            arguments: StatementArguments(wanted)
        )
        return rows.compactMap { row in
            guard let identifier: String = row["identifier"], let boardId: String = row["board_id"] else { return nil }
            return ScopePicker.Issue(identifier: identifier, boardId: boardId)
        }
    }

    /// #EXP-2275 (`scopeRepositoryCue`): the `owner/repo` of every worktree
    /// on the device (its steer `deviceId`).
    public static func deviceRepositories(_ db: Database, deviceId: String) throws -> [String] {
        try String.fetchAll(db, sql: """
            SELECT w.repo_full_name FROM device_worktrees w
            JOIN devices d ON d.id = w.device_row_id WHERE d.device_id = ?
            """, arguments: [deviceId])
    }

    /// The board's next identifier (`FEED-307`): the highest synced number
    /// on it + 1.
    public static func nextIdentifier(_ db: Database, board: BoardEntity) throws -> String {
        let max = try Int.fetchOne(db, sql: "SELECT MAX(number) FROM issues WHERE board_id = ?", arguments: [board.id]) ?? 0
        return "\(board.prefix)-\(max + 1)"
    }
}
