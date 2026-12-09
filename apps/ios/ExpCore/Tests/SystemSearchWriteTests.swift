import Foundation
import XCTest
@testable import ExpCore

/// #PERF-39: a Spotlight pass hung the main thread 3–4 s. `SystemSearch.write`
/// runs it off the main actor in bounded batches, with the same deletions,
/// items and identifiers as before.
final class SystemSearchWriteTests: XCTestCase {
    private func items(_ count: Int, from: Int = 0) -> [SystemSearch.Item] {
        (from..<from + count).map {
            SystemSearch.Item(id: "issue:\($0)", title: "Issue \($0)", subtitle: "EXP-\($0)", keywords: ["EXP-\($0)"])
        }
    }

    /// A large pass whose every index call blocks its thread never runs on
    /// the main actor, and the main actor keeps turning while it is awaited.
    @MainActor
    func testAMainActorCallerIsNeverBlockedWhileALargePassRuns() async throws {
        let log = SinkLog()
        var ticks = 0
        let ticker = Task { @MainActor in
            while !Task.isCancelled {
                ticks += 1
                try? await Task.sleep(for: .milliseconds(10))
            }
        }
        let all = items(1200)
        let next = try await SystemSearch.write(
            accountId: "a1", items: all, previous: nil, sink: log.sink(blocking: 25_000)
        )
        ticker.cancel()
        XCTAssertFalse(log.ranOnMain, "the pass ran on the main thread")
        XCTAssertEqual(next, Set(all.map(\.id)))
        // 12 batches × 25 ms ≈ 300 ms ≈ 30 ticks when the main actor is free; none when blocked.
        XCTAssertGreaterThan(ticks, 5, "the main actor was blocked while the pass ran")
        XCTAssertEqual(log.calls.first, .deleteDomain("account:a1"))
        let batches = log.calls.dropFirst().map { call -> [String] in
            guard case .index(let domain, let ids) = call else { XCTFail("\(call)"); return [] }
            XCTAssertEqual(domain, "account:a1")
            return ids
        }
        XCTAssertEqual(batches.count, 1200 / SystemSearch.writeBatch)
        XCTAssertTrue(batches.allSatisfy { $0.count <= SystemSearch.writeBatch })
        XCTAssertEqual(batches.flatMap { $0 }, all.map(\.id))
    }

    /// A later pass deletes exactly the ids that left (by their unique
    /// identifier, in bounded batches), never the domain, then upserts.
    func testALaterPassDeletesTheIdsThatLeft() async throws {
        let log = SinkLog()
        let previous = Set(items(250).map(\.id))
        let current = items(10, from: 240)
        let next = try await SystemSearch.write(accountId: "a1", items: current, previous: previous, sink: log.sink())
        XCTAssertEqual(next, Set(current.map(\.id)))
        var deleted: [String] = []
        var indexed: [String] = []
        for call in log.calls {
            switch call {
            case .deleteDomain: XCTFail("a later pass deleted the domain")
            case .deleteIdentifiers(let ids):
                XCTAssertTrue(indexed.isEmpty, "deleted after indexing")
                XCTAssertLessThanOrEqual(ids.count, SystemSearch.writeBatch)
                deleted += ids
            case .index(_, let ids): indexed += ids
            }
        }
        XCTAssertEqual(
            Set(deleted),
            Set(previous.subtracting(next ?? []).map { SystemSearch.uniqueIdentifier(accountId: "a1", itemId: $0) })
        )
        XCTAssertEqual(deleted.count, 240)
        XCTAssertEqual(indexed, current.map(\.id))
        XCTAssertEqual(SystemSearch.uniqueIdentifier(accountId: "a1", itemId: "issue:1"), "account:a1/issue:1")
    }

    /// A cancelled caller (signed out) stops between batches and reports nothing.
    func testACancelledPassStopsBetweenBatches() async throws {
        let log = SinkLog()
        let all = items(1000)
        let sink = log.sink(blocking: 20_000)
        let task = Task {
            try await SystemSearch.write(accountId: "a1", items: all, previous: nil, sink: sink)
        }
        try await Task.sleep(for: .milliseconds(50))
        task.cancel()
        let next = try await task.value
        XCTAssertNil(next)
        XCTAssertLessThan(log.calls.count, 1 + 1000 / SystemSearch.writeBatch)
    }
}

private final class SinkLog: @unchecked Sendable {
    enum Call: Equatable {
        case deleteDomain(String)
        case deleteIdentifiers([String])
        case index(String, [String])
    }

    private let lock = NSLock()
    private var log: [Call] = []
    private var onMain = false
    var calls: [Call] { lock.withLock { log } }
    var ranOnMain: Bool { lock.withLock { onMain } }

    private func record(_ call: Call, blocking micros: UInt32) {
        let main = pthread_main_np() != 0
        if micros > 0 { usleep(micros) } // blocks its thread, like building CSSearchableItems
        lock.withLock {
            onMain = onMain || main
            log.append(call)
        }
    }

    func sink(blocking micros: UInt32 = 0) -> SystemSearch.Sink {
        SystemSearch.Sink(
            deleteDomain: { self.record(.deleteDomain($0), blocking: micros) },
            deleteIdentifiers: { self.record(.deleteIdentifiers($0), blocking: micros) },
            index: { domain, items in self.record(.index(domain, items.map(\.id)), blocking: micros) }
        )
    }
}
