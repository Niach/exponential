import Foundation

// #EXP-2278 (fixtures/issue-ref-menu.json, whose `$comment` is the spec): THE
// `#` issue reference menu over EVERY member team. The caller ranks the
// whole pool with THE issue-search engine (no limit); this orders the ranked
// rows (exact identifier hits, then the home team, then the other teams),
// drops teams the viewer is not in, cuts at `limit` and badges every row
// that is not the home team's with its team's name. Mirrors the TS reference
// `arrangeIssueRefMenu` (packages/domain-contract/src/issue-ref-menu.ts).
public enum IssueRefMenu {
    public struct Team: Sendable, Equatable {
        public let id: String
        public let name: String

        public init(id: String, name: String) {
            self.id = id
            self.name = name
        }
    }

    public struct Entry<Row> {
        public let row: Row
        /// The row's team name when it is not the home team's; nil otherwise.
        public let badge: String?
    }

    /// The query's tokens as the engine normalizes them (issue-search.json):
    /// trimmed, one leading `#` dropped, lowercased, whitespace-split, each
    /// token shorn of one leading `#`, empties dropped.
    public static func tokens(_ query: String) -> [String] {
        var q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if q.hasPrefix("#") { q = String(q.dropFirst()).trimmingCharacters(in: .whitespacesAndNewlines) }
        return q.lowercased()
            .split(whereSeparator: { $0.isWhitespace })
            .map { $0.hasPrefix("#") ? String($0.dropFirst()) : String($0) }
            .filter { !$0.isEmpty }
    }

    public static func arrange<Row>(
        _ ranked: [Row],
        query: String,
        teamId: String?,
        teams: [Team],
        limit: Int,
        identifier: (Row) -> String,
        rowTeamId: (Row) -> String
    ) -> [Entry<Row>] {
        let names = Dictionary(teams.map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a })
        let tokens = Set(tokens(query))
        var exact: [Row] = []
        var own: [Row] = []
        var others: [Row] = []
        for row in ranked {
            let team = rowTeamId(row)
            guard names[team] != nil else { continue }
            if tokens.contains(identifier(row).lowercased()) { exact.append(row) }
            else if let teamId, team == teamId { own.append(row) }
            else { others.append(row) }
        }
        return (exact + own + others).prefix(max(0, limit)).map { row in
            let team = rowTeamId(row)
            return Entry(row: row, badge: teamId != nil && team == teamId ? nil : names[team])
        }
    }
}
