import GRDB
import XCTest
@testable import ExpCore

/// #EXP-2356: `SyncManager.shapeTables` is THE list of synced tables (Leave
/// team's drops, team-leave.json). A shape added without it asserted at sync
/// start in debug builds and kept a left team's rows in release ones (the
/// design-system shapes of #3883), so every way a synced table can appear is
/// checked against it here.
final class SyncedTablesTests: XCTestCase {
    /// Tables the client keeps itself: never a shape's.
    private static let localOnly: Set<String> = ["electric_offsets", "outbox", "app_record_outbox"]

    func testEveryShapeTaskWritesAListedTable() throws {
        let source = try String(
            contentsOf: URL(fileURLWithPath: #filePath)
                .deletingLastPathComponent()
                .appendingPathComponent("../Sources/Electric/SyncManager.swift"),
            encoding: .utf8
        )
        let tasks = source.components(separatedBy: "makeShapeTask(").dropFirst()
        let tables = try tasks.compactMap { task -> String? in
            guard task.hasPrefix("\n") else { return nil } // the declaration, not a call
            let match = try XCTUnwrap(task.firstMatch(of: /table: "([a-z_]+)"/), task.prefix(120).description)
            return String(match.1)
        }
        XCTAssertGreaterThan(tables.count, 40)
        XCTAssertEqual(Set(tables).subtracting(SyncManager.shapeTables), [])
        XCTAssertEqual(Set(SyncManager.shapeTables).subtracting(tables), [])
        XCTAssertEqual(SyncManager.shapeTables.count, Set(SyncManager.shapeTables).count)
    }

    func testEverySyncedTableOfTheSchemaIsListed() throws {
        let pool = try DatabasePool(path: NSTemporaryDirectory() + "synced-tables-\(UUID().uuidString).sqlite")
        try DatabaseManager.makeMigrator().migrate(pool)
        let tables = try pool.read { try Self.syncedTables($0) }
        XCTAssertEqual(Set(tables), Set(SyncManager.shapeTables))
    }

    func testLeaveTeamDropsTheTeamFromEverySyncedTable() async throws {
        let (db, accountId, sync) = try makeAccount()
        defer {
            db.closePool(forAccountId: accountId)
            DatabaseManager.deleteFiles(forAccountId: accountId)
        }
        let pool = try db.pool(forAccountId: accountId)
        try fillEverySyncedTable(pool, teams: ["left", "kept"])

        try await sync.dropLeftTeam(accountId: accountId, teamId: "left")

        try await pool.read { db in
            for table in try Self.syncedTables(db) {
                let columns = Set(try db.columns(in: table).map(\.name))
                let column = table == "teams" ? "id" : "team_id"
                guard columns.contains(column) else { continue }
                let left = try Int.fetchOne(db, sql: "SELECT count(*) FROM \(table) WHERE \(column) = 'left'")
                let kept = try Int.fetchOne(db, sql: "SELECT count(*) FROM \(table) WHERE \(column) = 'kept'")
                XCTAssertEqual(left, 0, "\(table) kept the left team's rows")
                XCTAssertEqual(kept, 1, "\(table) lost the kept team's rows")
            }
        }
    }

    func testResyncClearsEverySyncedTable() async throws {
        let (db, accountId, _) = try makeAccount()
        defer {
            db.closePool(forAccountId: accountId)
            DatabaseManager.deleteFiles(forAccountId: accountId)
        }
        let pool = try db.pool(forAccountId: accountId)
        try fillEverySyncedTable(pool, teams: ["t1"])

        try await db.clearAllData(forAccountId: accountId)

        try await pool.read { db in
            for table in try Self.syncedTables(db) {
                XCTAssertEqual(try Int.fetchOne(db, sql: "SELECT count(*) FROM \(table)"), 0, "\(table) survived a resync")
            }
        }
    }

    // MARK: - Helpers

    /// Every table of the migrated schema but the local-only ones: what the
    /// shapes write, independent of `shapeTables`.
    private static func syncedTables(_ db: Database) throws -> [String] {
        try String.fetchAll(db, sql: """
            SELECT name FROM sqlite_master WHERE type = 'table'
            AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'grdb_%' ORDER BY name
            """).filter { !localOnly.contains($0) }
    }

    private final class FakeKeychain: KeychainStoring, @unchecked Sendable {
        private let lock = NSLock()
        private var storage: [String: String] = [:]
        func get(_ key: String) throws -> String? { lock.withLock { storage[key] } }
        @discardableResult
        func set(_ key: String, value: String?) -> Bool {
            lock.withLock { storage[key] = value }
            return true
        }
        func delete(_ key: String) { lock.withLock { storage[key] = nil } }
    }

    private func makeAccount() throws -> (DatabaseManager, String, SyncManager) {
        let instance = "https://exp-2356.example.com"
        let user = "u-\(UUID().uuidString.prefix(8))"
        let auth = AuthRepository(accountStore: AccountStore(keychain: FakeKeychain()))
        auth.setInstanceUrl(instance)
        auth.setToken("t", email: "u@x.com", userId: user, onboardingKnown: true)
        let db = DatabaseManager()
        return (db, ServerAccount.makeId(instanceUrl: instance, userId: user), SyncManager(auth: auth, db: db))
    }

    /// One row per team in every synced table: its NOT NULL columns filled,
    /// `team_id` (or the team's own `id`) set (foreign keys off for the fill).
    private func fillEverySyncedTable(_ pool: DatabasePool, teams: [String]) throws {
        try pool.writeWithoutTransaction { db in
            try db.execute(sql: "PRAGMA foreign_keys = OFF")
            defer { try? db.execute(sql: "PRAGMA foreign_keys = ON") }
            for table in try Self.syncedTables(db) {
                let columns = try db.columns(in: table)
                for team in teams {
                    var names: [String] = []
                    var values: [DatabaseValueConvertible?] = []
                    for column in columns {
                        let value: DatabaseValueConvertible?
                        if column.name == "id" {
                            value = table == "teams" ? team : "\(table)-\(team)"
                        } else if column.name == "team_id" {
                            value = team
                        } else if column.isNotNull && column.defaultValueSQL == nil {
                            value = column.type.uppercased().contains("INT") || column.type.uppercased() == "BOOLEAN"
                                || column.type.uppercased().contains("REAL") || column.type.uppercased() == "DOUBLE"
                                ? 0 : "x-\(team)"
                        } else {
                            continue
                        }
                        names.append("\"\(column.name)\"")
                        values.append(value)
                    }
                    let marks = Array(repeating: "?", count: names.count).joined(separator: ", ")
                    try db.execute(
                        sql: "INSERT INTO \"\(table)\" (\(names.joined(separator: ", "))) VALUES (\(marks))",
                        arguments: StatementArguments(values)
                    )
                }
            }
        }
    }
}
