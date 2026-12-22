import Foundation
import GRDB
import XCTest
@testable import ExpCore

/// #PERF-42: what the main thread pays while a sync keeps the account's
/// database busy. A synchronous read waits for a reader connection, a
/// synchronous write for the writer; an awaited read and `enqueueWrite` do not.
final class MainThreadStallTests: XCTestCase {
    private var pool: DatabasePool!
    private var path: URL!
    private static let hold: TimeInterval = 1

    override func setUpWithError() throws {
        path = FileManager.default.temporaryDirectory.appendingPathComponent("stall-\(UUID().uuidString).sqlite")
        var config = Configuration()
        config.journalMode = .wal
        pool = try DatabasePool(path: path.path, configuration: config)
        try pool.write { db in try db.execute(sql: "CREATE TABLE t (id TEXT PRIMARY KEY)") }
    }

    override func tearDownWithError() throws {
        try pool.close()
        for suffix in ["", "-wal", "-shm"] {
            try? FileManager.default.removeItem(atPath: path.path + suffix)
        }
    }

    /// Every reader connection held for `hold`; returns once they all are.
    private func holdReaders() -> DispatchGroup {
        let done = DispatchGroup()
        let held = DispatchSemaphore(value: 0)
        let pool = pool!
        for _ in 0..<pool.configuration.maximumReaderCount {
            Thread.detachNewThread { [done] in
                done.enter()
                try? pool.read { _ in
                    held.signal()
                    Thread.sleep(forTimeInterval: Self.hold)
                }
                done.leave()
            }
        }
        for _ in 0..<pool.configuration.maximumReaderCount { held.wait() }
        return done
    }

    private func holdWriter() {
        let held = DispatchSemaphore(value: 0)
        let pool = pool!
        Thread.detachNewThread {
            try? pool.write { _ in
                held.signal()
                Thread.sleep(forTimeInterval: Self.hold)
            }
        }
        held.wait()
    }

    /// The longest gap between two turns of a 10 ms main-actor ticker while `work` runs.
    @MainActor
    private func longestStall(_ work: @MainActor () async throws -> Void) async rethrows -> TimeInterval {
        var last = Date()
        var longest: TimeInterval = 0
        let ticker = Task { @MainActor in
            while !Task.isCancelled {
                longest = max(longest, Date().timeIntervalSince(last))
                last = Date()
                try? await Task.sleep(for: .milliseconds(10))
            }
        }
        await Task.yield()
        try await work()
        longest = max(longest, Date().timeIntervalSince(last))
        ticker.cancel()
        return longest
    }

    @MainActor
    func testASyncReadStallsMainWhileTheReadersAreBusy() async throws {
        let pool = pool!
        _ = holdReaders()
        let sync = try await longestStall { _ = try Self.blockingCount(pool) }
        try await Task.sleep(for: .seconds(0.2))
        _ = holdReaders()
        let awaited = try await longestStall {
            _ = try await pool.read { db in try Int.fetchOne(db, sql: "SELECT COUNT(*) FROM t") }
        }
        print("PERF-42 read: sync \(Int(sync * 1000)) ms, awaited \(Int(awaited * 1000)) ms on main")
        XCTAssertGreaterThan(sync, Self.hold * 0.7)
        XCTAssertLessThan(awaited, Self.hold * 0.5)
    }

    /// The synchronous overload (an async context would pick the awaited one).
    private static func blockingCount(_ pool: DatabasePool) throws -> Int? {
        try pool.read { db in try Int.fetchOne(db, sql: "SELECT COUNT(*) FROM t") }
    }

    private static func blockingInsert(_ pool: DatabasePool, _ id: String) throws {
        try pool.write { db in try db.execute(sql: "INSERT INTO t VALUES (?)", arguments: [id]) }
    }

    @MainActor
    func testAnEnqueuedWriteNeverStallsMainAndKeepsItsOrder() async throws {
        let pool = pool!
        holdWriter()
        let sync = try await longestStall { try Self.blockingInsert(pool, "sync") }
        holdWriter()
        let queued = await longestStall {
            pool.enqueueWrite { db in try db.execute(sql: "INSERT INTO t VALUES ('a')") }
            pool.enqueueWrite { db in try db.execute(sql: "DELETE FROM t WHERE id = 'a'") }
            pool.enqueueWrite { db in try db.execute(sql: "INSERT INTO t VALUES ('b')") }
        }
        print("PERF-42 write: sync \(Int(sync * 1000)) ms, enqueued \(Int(queued * 1000)) ms on main")
        XCTAssertGreaterThan(sync, Self.hold * 0.7)
        XCTAssertLessThan(queued, Self.hold * 0.5)
        // An awaited write queues behind them all.
        let ids = try await pool.write { db in try String.fetchAll(db, sql: "SELECT id FROM t ORDER BY id") }
        XCTAssertEqual(ids, ["b", "sync"])
    }
}
