import GRDB
import XCTest
@testable import ExpCore

/// #EXP-2431 (domain core P3): `SyncedSchema` (generated from rows.json +
/// rows-swift.json) against the hand-written migrations, and
/// `SyncedSchema.reconcile`: a missing column is added with the rows kept, an
/// incompatible table is rebuilt and re-snapshotted alone, local-only tables
/// are never touched.
final class SyncedSchemaTests: XCTestCase {
    private var tempDir: URL!

    override func setUpWithError() throws {
        tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("synced-schema-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: tempDir)
        tempDir = nil
    }

    private func pool(_ name: String = "store") throws -> DatabasePool {
        try DatabasePool(path: tempDir.appendingPathComponent("\(name).sqlite").path)
    }

    /// The hand-written migrations alone, without the reconcile step.
    private func migratedPool() throws -> DatabasePool {
        let pool = try pool()
        try DatabaseManager.makeMigrator().migrate(pool)
        return pool
    }

    private func offset(_ shape: String, _ pool: DatabasePool) throws -> ElectricOffset? {
        try pool.read { try ElectricOffset.fetchOne($0, key: shape) }
    }

    private func liveOffsets(_ shapes: [String], _ db: Database) throws {
        for shape in shapes {
            try ElectricOffset(shape: shape, handle: "h-\(shape)", offset: "7_1", needsRefetch: false, isLive: true).save(db)
        }
    }

    private func issue(_ id: String) -> IssueEntity {
        IssueEntity(
            id: id, boardId: "b1", number: 1, identifier: "EXP-1", title: "Title", description: nil,
            status: "backlog", priority: "none", assigneeId: nil, creatorId: nil, source: "user", dueDate: nil,
            sortOrder: 1, completedAt: nil, duplicateOfId: nil, createdAt: "2026-01-01", updatedAt: "2026-01-01",
            viaAppId: "app-1"
        )
    }

    private func board(_ id: String) -> BoardEntity {
        BoardEntity(
            id: id, teamId: "t1", name: "Board", slug: "board", prefix: "EXP", color: "#fff", sortOrder: 2,
            repositoryId: nil, createdAt: "2026-01-01", updatedAt: "2026-01-01"
        )
    }

    // MARK: - A fresh DB

    func testFreshDatabaseMatchesTheGeneratedSchema() throws {
        let pool = try migratedPool()
        try pool.read { db in
            for table in SyncedSchema.tables {
                XCTAssertTrue(try db.tableExists(table.name), "\(table.name) missing")
                XCTAssertEqual(try db.primaryKey(table.name).columns, table.primaryKey, "\(table.name) primary key")
                let stored = try db.columns(in: table.name).map {
                    SyncedSchema.Column($0.name, $0.type, notNull: $0.isNotNull, default: $0.defaultValueSQL)
                }
                XCTAssertEqual(
                    stored.sorted { $0.name < $1.name }, table.columns.sorted { $0.name < $1.name },
                    "\(table.name): the migrations and rows-swift.json disagree"
                )
            }
        }
        // Nothing to repair, nothing re-snapshotted.
        let repairs = try pool.write { try SyncedSchema.reconcile($0) }
        XCTAssertEqual(repairs, [:])
        XCTAssertEqual(try pool.read { try ElectricOffset.fetchCount($0) }, 0)
    }

    func testSyncedSchemaCoversExactlyTheShapeTables() {
        XCTAssertEqual(Set(SyncedSchema.tables.map(\.name)), Set(SyncManager.shapeTables))
        for table in SyncedSchema.tables {
            XCTAssertEqual(table.shape, table.name.replacingOccurrences(of: "_", with: "-"))
        }
    }

    /// The oldest store this file still upgrades (`v1_initial`) ends where a
    /// fresh install does, so an update rebuilds nothing.
    func testAnUpgradedStoreNeedsNoRepair() throws {
        let pool = try pool()
        let migrator = DatabaseManager.makeMigrator()
        try migrator.migrate(pool, upTo: "v1_initial")
        try migrator.migrate(pool)
        XCTAssertEqual(try pool.write { try SyncedSchema.reconcile($0) }, [:])
    }

    func testRunMigrationsIsIdempotentWithTheReconcileStep() throws {
        let pool = try pool()
        try DatabaseManager.runMigrations(on: pool)
        try DatabaseManager.runMigrations(on: pool)
        XCTAssertEqual(try pool.write { try SyncedSchema.reconcile($0) }, [:])
    }

    // MARK: - A missing column

    func testMissingColumnIsAddedAndTheRowsStay() throws {
        let pool = try migratedPool()
        try pool.write { db in
            try self.issue("i1").save(db)
            try self.board("b1").save(db)
            try self.liveOffsets(["issues", "boards"], db)
            // An older store: the column did not exist yet.
            try db.execute(sql: #"ALTER TABLE "issues" DROP COLUMN "via_app_id""#)
        }

        let repairs = try pool.write { try SyncedSchema.reconcile($0) }

        XCTAssertEqual(repairs, ["issues": .added(["via_app_id"])])
        try pool.read { db in
            XCTAssertTrue(try db.columns(in: "issues").contains { $0.name == "via_app_id" })
            let kept = try XCTUnwrap(try IssueEntity.fetchOne(db, key: "i1"))
            XCTAssertEqual(kept.title, "Title")
            XCTAssertNil(kept.viaAppId, "the added column reads its default until the re-snapshot")
        }
        // The shape re-snapshots so the kept rows come back carrying the column.
        XCTAssertEqual(try offset("issues", pool), ElectricOffset.refetch(shape: "issues"))
        XCTAssertEqual(try offset("boards", pool)?.isLive, true, "another shape is untouched")
        // And the next row with the column saves.
        try pool.write { try self.issue("i2").save($0) }
        XCTAssertEqual(try pool.read { try IssueEntity.fetchOne($0, key: "i2")?.viaAppId }, "app-1")
    }

    // MARK: - An incompatible change

    func testIncompatibleChangeRebuildsAndResyncsOnlyThatTable() throws {
        let pool = try migratedPool()
        try pool.write { db in
            try self.issue("i1").save(db)
            try self.board("b1").save(db)
            try self.liveOffsets(["issues", "boards"], db)
            try MessageOutboxEntity(clientId: "c1", sessionId: "s1", text: "hi", createdAt: "2026-01-01").save(db)
            // An older store typed `sort_order` as TEXT.
            try db.execute(sql: #"ALTER TABLE "boards" RENAME COLUMN "sort_order" TO "old_sort_order""#)
            try db.execute(sql: #"ALTER TABLE "boards" DROP COLUMN "old_sort_order""#)
            try db.execute(sql: #"ALTER TABLE "boards" ADD COLUMN "sort_order" TEXT"#)
        }
        let boardIndexes = try pool.read { db in try db.indexes(on: "boards").map(\.name).sorted() }
        XCTAssertFalse(boardIndexes.isEmpty)

        let repairs = try pool.write { try SyncedSchema.reconcile($0) }

        XCTAssertEqual(repairs, ["boards": .rebuilt(reason: "sort_order is TEXT, not DOUBLE")])
        try pool.read { db in
            XCTAssertEqual(try BoardEntity.fetchCount(db), 0, "the rebuilt table starts empty")
            XCTAssertEqual(try db.indexes(on: "boards").map(\.name).sorted(), boardIndexes, "its indexes come back")
            XCTAssertEqual(try IssueEntity.fetchCount(db), 1, "another synced table keeps its rows")
            XCTAssertEqual(try MessageOutboxEntity.fetchCount(db), 1, "the outbox is never touched")
        }
        XCTAssertEqual(try offset("boards", pool), ElectricOffset.refetch(shape: "boards"))
        XCTAssertEqual(try offset("issues", pool)?.isLive, true)
        // The rebuilt table matches a fresh one and takes rows again.
        XCTAssertEqual(try pool.write { try SyncedSchema.reconcile($0) }, [:])
        try pool.write { try self.board("b2").save($0) }
        XCTAssertEqual(try pool.read { try BoardEntity.fetchOne($0, key: "b2")?.sortOrder }, 2)
    }

    func testDroppedNotNullRebuilds() throws {
        let pool = try migratedPool()
        try pool.write { db in
            try self.liveOffsets(["boards"], db)
            // `boards.repository_id` is nullable; this store still demands it.
            try db.execute(sql: #"ALTER TABLE "boards" DROP COLUMN "repository_id""#)
            try db.execute(sql: #"ALTER TABLE "boards" ADD COLUMN "repository_id" TEXT NOT NULL DEFAULT ''"#)
        }
        let repairs = try pool.write { try SyncedSchema.reconcile($0) }
        XCTAssertEqual(repairs, ["boards": .rebuilt(reason: "repository_id dropped NOT NULL")])
        XCTAssertEqual(try offset("boards", pool), ElectricOffset.refetch(shape: "boards"))
    }

    func testAMissingTableIsCreated() throws {
        let pool = try migratedPool()
        try pool.write { db in try db.execute(sql: #"DROP TABLE "cloud_devices""#) }
        XCTAssertEqual(try pool.write { try SyncedSchema.reconcile($0) }, ["cloud_devices": .created])
        XCTAssertEqual(try pool.write { try SyncedSchema.reconcile($0) }, [:])
    }

    func testAffinity() {
        XCTAssertEqual(SyncedSchema.affinity("TEXT"), "TEXT")
        XCTAssertEqual(SyncedSchema.affinity("INTEGER"), "INTEGER")
        XCTAssertEqual(SyncedSchema.affinity("DOUBLE"), "REAL")
        XCTAssertEqual(SyncedSchema.affinity("BOOLEAN"), "NUMERIC")
        XCTAssertEqual(SyncedSchema.affinity(""), "BLOB")
    }
}
