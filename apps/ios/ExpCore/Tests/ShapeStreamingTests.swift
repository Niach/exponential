import Foundation
import GRDB
import XCTest
@testable import ExpCore

/// #ERR-54 (Android: #166): after a handle rotation every shape re-snapshots
/// at once, each response an Electric chunk of up to ~10.5 MB. A response is
/// downloaded to a file, read one element at a time and applied
/// `shapeApplyBatch` messages at a time inside ONE transaction: a snapshot's
/// wipe and its rows still land together, a bad body rolls all of it back,
/// and no shape holds its whole chunk in memory.
final class ShapeStreamingTests: XCTestCase {
    private struct Row: Codable, Equatable, Sendable, FetchableRecord, PersistableRecord {
        static let databaseTableName = "t"
        let id: String
        let title: String
    }

    // MARK: - Reading a body one element at a time

    private func elements(_ json: String) throws -> [String] {
        var reader = ShapeBodyReader(Data(json.utf8))
        var out: [String] = []
        while let element = try reader.next() { out.append(String(decoding: element, as: UTF8.self)) }
        return out
    }

    func testReaderSplitsTopLevelElementsOnly() throws {
        let body = #"""
         [ {"a": "x, y]}"}, {"b": {"c": [1, 2, {"d": "\"}"}]}} ,
          {"e": "\\"}]
        """#
        XCTAssertEqual(try elements(body), [
            #"{"a": "x, y]}"}"#,
            #"{"b": {"c": [1, 2, {"d": "\"}"}]}}"#,
            #"{"e": "\\"}"#,
        ])
    }

    func testBlankAndEmptyBodiesHoldNoElements() throws {
        XCTAssertEqual(try elements(""), [])
        XCTAssertEqual(try elements(" \n"), [])
        XCTAssertEqual(try elements("[]"), [])
        XCTAssertEqual(try elements(" [ \n ] "), [])
    }

    /// REV-15: a body that is not an array of messages is a poll error, never
    /// "no messages" (that persisted the response's offset and skipped its rows).
    func testMalformedBodiesThrow() {
        for body in [
            #"{"headers": {}}"#,
            #"[{"a": 1}"#,
            #"[{"a": "unterminated}]"#,
            #"[{"a": 1} {"b": 2}]"#,
            #"[{"a": 1},,{"b": 2}]"#,
            "<html>maintenance</html>",
        ] {
            XCTAssertThrowsError(try elements(body), body)
        }
    }

    func testDecodeMessagesFailsOnAMangledBody() throws {
        let client = makeClient(pool: try DatabaseQueuePoolFixture.make(self), session: makeShapeSession())
        XCTAssertThrowsError(try client.decodeMessages(Data("<html>".utf8)))
        XCTAssertThrowsError(try client.decodeMessages(Data(#"[{"headers": {"control": "up-to-date"}}, 3]"#.utf8)))
        XCTAssertEqual(try client.decodeMessages(Data(#"[{"headers": {"control": "up-to-date"}}]"#.utf8)).count, 1)
    }

    // MARK: - Spool

    func testSpoolPrepareDeletesLeftoversAndTakeLeavesNoFile() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("spool-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try Data("left over".utf8).write(to: dir.appendingPathComponent("crashed-mid-poll"))
        XCTAssertEqual(ShapeSpool.prepare(dir), dir)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: dir.path), [])

        let downloaded = FileManager.default.temporaryDirectory.appendingPathComponent("download-\(UUID().uuidString)")
        try Data("[1]".utf8).write(to: downloaded)
        XCTAssertEqual(try ShapeSpool.take(downloaded), Data("[1]".utf8))
        XCTAssertFalse(FileManager.default.fileExists(atPath: downloaded.path))
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: ShapeSpool.directory.path), [])
    }

    // MARK: - A rotated shape's refetch, end to end

    private static func snapshotBody(rows: Int, tail: String = #"{"headers": {"control": "up-to-date"}}"#) -> Data {
        var parts = (0..<rows).map { i in
            #"{"headers": {"operation": "insert"}, "key": "\"public\".\"t\"/\"n\#(i)\"", "value": {"id": "n\#(i)", "title": "new \#(i)"}}"#
        }
        parts.append(tail)
        return Data("[\(parts.joined(separator: ",\n"))]".utf8)
    }

    /// Serves the snapshot body on `offset=-1`, a bare up-to-date otherwise.
    private final class SnapshotServer: URLProtocol {
        static let body = Locked(Data())
        static let snapshots = Locked(0)

        override class func canInit(with request: URLRequest) -> Bool { true }
        override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

        override func startLoading() {
            let query = URLComponents(url: request.url!, resolvingAgainstBaseURL: false)?.queryItems ?? []
            let snapshot = query.contains { $0.name == "offset" && $0.value == "-1" }
            if snapshot { Self.snapshots.mutate { $0 += 1 } }
            let response = HTTPURLResponse(
                url: request.url!, statusCode: 200, httpVersion: nil,
                headerFields: ["electric-handle": "h-new", "electric-offset": "10_0"]
            )!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            let body = snapshot ? Self.body.value : Data(#"[{"headers": {"control": "up-to-date"}}]"#.utf8)
            // In pieces, as the network hands it over.
            var start = 0
            while start < body.count {
                let end = min(start + 64 * 1024, body.count)
                client?.urlProtocol(self, didLoad: body.subdata(in: start..<end))
                start = end
            }
            client?.urlProtocolDidFinishLoading(self)
        }

        override func stopLoading() {}
    }

    private func makeClient(
        pool: DatabasePool, session: URLSession, batches: Locked<[Int]> = Locked([])
    ) -> ShapeClient<Row> {
        ShapeClient<Row>(
            shapeName: "t", urlPath: "/api/shapes/t", accountId: "streaming-\(UUID().uuidString)",
            baseUrlProvider: { "https://shape.test" }, tokenProvider: { "token" },
            pool: pool, session: session,
            applyMessages: { db, messages in
                batches.mutate { $0.append(messages.count) }
                try applyMessages(messages, name: "t", table: "t", db: db)
            }
        )
    }

    private func rotatedPool() throws -> DatabasePool {
        let accountId = "streaming-\(UUID().uuidString)"
        let manager = DatabaseManager()
        addTeardownBlock {
            manager.closePool(forAccountId: accountId)
            DatabaseManager.deleteFiles(forAccountId: accountId)
        }
        let pool = try manager.pool(forAccountId: accountId)
        try pool.write { db in
            try db.create(table: "t") { t in
                t.primaryKey("id", .text)
                t.column("title", .text).notNull()
            }
            for i in 0..<3 { try Row(id: "stale\(i)", title: "stale").insert(db) }
            // The 409 left the replacement handle with the refetch marker.
            try ElectricOffset(shape: "t", handle: "h-new", offset: "-1", needsRefetch: true).save(db)
        }
        return pool
    }

    private func runUntil(_ client: ShapeClient<Row>, _ done: @escaping @Sendable () throws -> Bool) async throws {
        let loop = Task { try await client.run() }
        defer { loop.cancel() }
        for _ in 0..<200 {
            if try done() { return }
            try await Task.sleep(for: .milliseconds(25))
        }
        XCTFail("the poll never finished")
    }

    func testARefetchAppliesInBoundedBatchesInOneTransaction() async throws {
        let pool = try rotatedPool()
        SnapshotServer.body.mutate { $0 = Self.snapshotBody(rows: 1_234) }
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [SnapshotServer.self]
        let batches = Locked<[Int]>([])
        let client = makeClient(pool: pool, session: URLSession(configuration: config), batches: batches)

        try await runUntil(client) {
            try pool.read { try ElectricOffset.fetchOne($0, key: "t") }?.isLive == true
        }

        let ids = try await pool.read { try String.fetchAll($0, sql: "SELECT id FROM t") }
        XCTAssertEqual(ids.count, 1_234)
        XCTAssertFalse(ids.contains { $0.hasPrefix("stale") }, "the refetch replaced the stale rows")
        // The wipe + 1,234 inserts + up-to-date, ≤ 500 at a time.
        XCTAssertEqual(batches.value.prefix(3), [500, 500, 236])
        XCTAssertTrue(batches.value.allSatisfy { $0 <= shapeApplyBatch })
        let saved = try await pool.read { try ElectricOffset.fetchOne($0, key: "t") }
        XCTAssertEqual(saved?.offset, "10_0")
        XCTAssertEqual(saved?.needsRefetch, false)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: ShapeSpool.directory.path), [])
    }

    /// A body that breaks after 600 good rows rolls the whole response back:
    /// the stale rows stay, the marker stays, and the next poll asks again
    /// (at the backoff, never in a tight loop).
    func testABrokenBodyRollsTheWholeResponseBack() async throws {
        let pool = try rotatedPool()
        SnapshotServer.body.mutate { $0 = Self.snapshotBody(rows: 600, tail: "42") }
        SnapshotServer.snapshots.mutate { $0 = 0 }
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [SnapshotServer.self]
        let client = makeClient(pool: pool, session: URLSession(configuration: config))

        try await runUntil(client) { SnapshotServer.snapshots.value >= 2 }

        let ids = try await pool.read { try String.fetchAll($0, sql: "SELECT id FROM t ORDER BY id") }
        XCTAssertEqual(ids, ["stale0", "stale1", "stale2"])
        let saved = try await pool.read { try ElectricOffset.fetchOne($0, key: "t") }
        XCTAssertEqual(saved?.needsRefetch, true)
        XCTAssertEqual(saved?.offset, "-1")
    }

    /// A must-refetch inside a snapshot's body: the snapshot rolls back (no
    /// half-replaced table) and the shape stays marked.
    func testMustRefetchInsideASnapshotKeepsTheOldRows() async throws {
        let pool = try rotatedPool()
        SnapshotServer.body.mutate { $0 = Self.snapshotBody(rows: 700, tail: #"{"headers": {"control": "must-refetch"}}"#) }
        SnapshotServer.snapshots.mutate { $0 = 0 }
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [SnapshotServer.self]
        let client = makeClient(pool: pool, session: URLSession(configuration: config))

        try await runUntil(client) { SnapshotServer.snapshots.value >= 1 }
        try await Task.sleep(for: .milliseconds(200))

        let count = try await pool.read { try Row.fetchCount($0) }
        XCTAssertEqual(count, 3)
        let saved = try await pool.read { try ElectricOffset.fetchOne($0, key: "t") }
        XCTAssertEqual(saved?.needsRefetch, true)
    }
}

/// A throwaway on-disk pool per test.
enum DatabaseQueuePoolFixture {
    static func make(_ test: XCTestCase) throws -> DatabasePool {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("shape-streaming-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        test.addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        return try DatabasePool(path: dir.appendingPathComponent("t.sqlite").path)
    }
}
