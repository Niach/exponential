import Foundation
import GRDB
import XCTest
@testable import ExpCore

// #EXP-2744: phones sync the session ROOTS whole (`session-roots`) and read
// the children on demand from `sessions` (`log=changes_only` + subset
// snapshots, web `lib/session-children.ts`), both into the ONE local
// `sessions` table.
final class SessionChildrenTests: XCTestCase {
    private var tempDir: URL!
    private var pool: DatabasePool!
    private let at = "2026-12-13T09:00:00Z"

    override func setUpWithError() throws {
        tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("session-children-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        pool = try DatabasePool(path: tempDir.appendingPathComponent("t.sqlite").path)
        try DatabaseManager.runMigrations(on: pool)
    }

    override func tearDownWithError() throws {
        try? pool.close()
        pool = nil
        try? FileManager.default.removeItem(at: tempDir)
        tempDir = nil
    }

    private func row(_ id: String, parent: String? = nil, root: String? = nil, ended: Bool = false, title: String? = nil) -> SessionEntity {
        SessionEntity(
            id: id, teamId: "t1", parentId: parent, rootId: root ?? parent, depth: parent == nil ? 0 : 1,
            userId: "u1", deviceId: "d1",
            status: ended ? DomainContract.sessionStatusEnded : DomainContract.sessionStatusRunning,
            endedAt: ended ? at : nil, title: title, createdAt: at, updatedAt: at
        )
    }

    private func seed(_ rows: SessionEntity...) throws {
        try pool.write { db in for row in rows { try row.save(db) } }
    }

    private func ids() throws -> [String] {
        try pool.read { try String.fetchAll($0, sql: #"SELECT "id" FROM "sessions" ORDER BY "id""#) }
    }

    private func query(_ items: [URLQueryItem]) -> [String: String] {
        Dictionary(items.map { ($0.name, $0.value ?? "") }, uniquingKeysWith: { _, last in last })
    }

    // MARK: - The requests

    func testSubsetRequestsReadASnapshotOfTheSubsetOnly() {
        let live = query(SessionSubset.liveChildren.queryItems)
        XCTAssertEqual(live["offset"], "-1")
        XCTAssertEqual(live["log"], "changes_only")
        XCTAssertEqual(live["subset__where"], #""parent_id" IS NOT NULL AND "ended_at" IS NULL"#)
        XCTAssertNil(live["subset__params"])

        let tree = query(SessionSubset.tree(rootId: "r1").queryItems)
        XCTAssertEqual(tree["log"], "changes_only")
        XCTAssertEqual(tree["subset__where"], #""root_id" = $1 AND "parent_id" IS NOT NULL"#)
        XCTAssertEqual(tree["subset__params"], #"{"1":"r1"}"#)

        let rows = query(SessionSubset.rows(["c2", "", "c1", "c2"])!.queryItems)
        XCTAssertEqual(rows["subset__where"], #""id" IN ($1, $2)"#)
        XCTAssertEqual(rows["subset__params"], #"{"1":"c1","2":"c2"}"#)
        XCTAssertEqual(rows["subset__limit"], "2")
        XCTAssertNil(SessionSubset.rows(["", ""]))
    }

    func testTheChildrenStreamAsksForChangesOnly() {
        let fresh = query(ShapeClient<SessionEntity>.queryItems(saved: nil, goLive: false, cursor: nil, changesOnly: true))
        // From the log's head: `-1` replays every change the log kept.
        XCTAssertEqual(fresh["offset"], "now")
        XCTAssertEqual(fresh["log"], "changes_only")
        let saved = ElectricOffset(shape: "session-children", handle: "h", offset: "5_0", needsRefetch: false, isLive: true)
        let live = query(ShapeClient<SessionEntity>.queryItems(saved: saved, goLive: true, cursor: "c", changesOnly: true))
        XCTAssertEqual(live["offset"], "5_0")
        XCTAssertEqual(live["handle"], "h")
        XCTAssertEqual(live["live"], "true")
        XCTAssertEqual(live["log"], "changes_only")
        // Every other shape reads its full log, as before.
        let full = query(ShapeClient<SessionEntity>.queryItems(saved: nil, goLive: false, cursor: nil, changesOnly: false))
        XCTAssertNil(full["log"])
        XCTAssertEqual(full["offset"], "-1")
    }

    // MARK: - The two sources, one table

    func testARootsRefetchKeepsTheChildrenItDoesNotOwn() async throws {
        try seed(row("r1"), row("r-gone"), row("c1", parent: "r1"))
        try await applyBatch(
            messages: [.mustRefetch, .insert(key: #""public"."sessions"/"r1""#, value: row("r1", title: "Fresh"))],
            name: "session-roots", table: "sessions", pool: pool, scope: #""parent_id" IS NULL"#
        )
        XCTAssertEqual(try ids(), ["c1", "r1"])
        let title = try await pool.read { try SessionEntity.fetchOne($0, key: "r1")?.title }
        XCTAssertEqual(title, "Fresh")
    }

    func testTheChangesOnlyStreamUpdatesOnlyHeldRowsAndInsertsNewOnes() async throws {
        try seed(row("r1"), row("c1", parent: "r1"))
        let partial = { (id: String) in
            ShapeMessage<SessionEntity>.partialUpdate(
                key: #""public"."sessions"/"\#(id)""#,
                columns: try! JSONSerialization.data(withJSONObject: ["id": id, "title": "Renamed"])
            )
        }
        try await applyBatch(
            messages: [partial("c1"), partial("c-unknown"), .insert(key: #""public"."sessions"/"c2""#, value: row("c2", parent: "r1"))],
            name: "session-children", table: "sessions", pool: pool
        )
        XCTAssertEqual(try ids(), ["c1", "c2", "r1"])
        let title = try await pool.read { try SessionEntity.fetchOne($0, key: "c1")?.title }
        XCTAssertEqual(title, "Renamed")
    }

    // MARK: - A snapshot's write

    func testATreeSnapshotReplacesItsChildrenButNotWhatTheStreamTouched() throws {
        try seed(row("r1"), row("c-gone", parent: "r1"), row("c-new", parent: "r1"), row("c-other", parent: "r2"))
        let recheck = try pool.write { db in
            try SessionSubset.tree(rootId: "r1").apply(
                [row("c1", parent: "r1", ended: true), row("c2", parent: "r1")], touched: ["c2", "c-new"], db: db
            )
        }
        // c-gone left the tree; c-new arrived on the stream after the
        // snapshot was taken; c2 may be older than the stream's write.
        XCTAssertEqual(try ids(), ["c-new", "c-other", "c1", "c2", "r1"])
        XCTAssertEqual(recheck, ["c2"])
    }

    func testALiveSnapshotRereadsTheLiveRowsItLacksInsteadOfDroppingThem() throws {
        try seed(row("r1"), row("c-ended-since", parent: "r1"), row("c-done", parent: "r1", ended: true))
        let recheck = try pool.write { db in
            try SessionSubset.liveChildren.apply([row("c1", parent: "r1")], touched: [], db: db)
        }
        XCTAssertEqual(try ids(), ["c-done", "c-ended-since", "c1", "r1"])
        XCTAssertEqual(recheck, ["c-ended-since"])
    }

    func testAnIdSnapshotDropsTheRowsTheServerNoLongerShows() throws {
        try seed(row("r1"), row("c-gone", parent: "r1"))
        let recheck = try pool.write { db in
            try SessionSubset.ids(["c-gone", "c1"]).apply([row("c1", parent: "r1")], touched: [], db: db)
        }
        XCTAssertEqual(try ids(), ["c1", "r1"])
        XCTAssertEqual(recheck, [])
    }

    func testASubsetSnapshotBodyDecodesItsInserts() throws {
        let value = #"{"id":"c1","team_id":"t1","parent_id":"r1","root_id":"r1","depth":"1","user_id":"u1","device_id":"d1","status":"running","computer_use":"false","busy":"false","background":"false","needs_input":"false","shared":"true","clear_tree":"false","sandboxed":"false","created_at":"\#(at)","updated_at":"\#(at)"}"#
        let body = #"{"metadata":{"xmin":"1"},"data":[{"key":"k","headers":{"operation":"insert"},"value":\#(value)}]}"#
        XCTAssertEqual(try SubsetSnapshot.rows(Data(body.utf8), as: SessionEntity.self).map(\.id), ["c1"])
        XCTAssertEqual(electricKeyId(#""public"."sessions"/"c1""#), "c1")
    }

    func testASchemaRepairOfSessionsResyncsBothOfItsReaders() {
        XCTAssertEqual(SyncedSchema.readers(of: "sessions"), ["session-roots", "session-children"])
        XCTAssertEqual(SyncedSchema.readers(of: "issues"), ["issues"])
    }
}
