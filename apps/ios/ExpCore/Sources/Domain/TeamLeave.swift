import Foundation

/// #FEED-328 (packages/domain-contract/fixtures/team-leave.json): what a
/// client drops, and where it lands, when the viewer leaves a team. Replays
/// the TS reference `@exp/domain-contract/team-leave` (desktop
/// `domain::team_leave`, Android `TeamLeave.kt`).
public enum TeamLeave {
    /// `landing`: where each client goes once the leave succeeded.
    public enum Landing {
        public static let phone = "home"
        public static let desktop = "home"
        public static let web = "/t/default"
    }

    /// `failure`: the failed-action toast's `Couldn't <verb> <thing>`.
    public enum Failure {
        public static let verb = "leave"
        public static let thing = "the team"
    }

    /// One synced table: its name and its columns.
    public struct SyncedTable: Equatable, Sendable {
        public let name: String
        public let columns: [String]
        public init(name: String, columns: [String]) {
            self.name = name
            self.columns = columns
        }
    }

    /// One local delete: `DELETE FROM <table> WHERE <column> = <team id>`.
    public struct Drop: Equatable, Sendable {
        public let table: String
        public let column: String
        public init(table: String, column: String) {
            self.table = table
            self.column = column
        }
    }
}

/// The local rows a left team takes with it: the `teams` row by `id`, and in
/// every other synced table with a `team_id` column, the team's rows by
/// `team_id`. Input order kept; other tables wait for the refetch.
public func teamLeaveDrops(tables: [TeamLeave.SyncedTable]) -> [TeamLeave.Drop] {
    tables.compactMap { table in
        if table.name == "teams" { return TeamLeave.Drop(table: "teams", column: "id") }
        if table.columns.contains("team_id") { return TeamLeave.Drop(table: table.name, column: "team_id") }
        return nil
    }
}
