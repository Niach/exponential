import Foundation
import XCTest
@testable import ExpCore

// #EXP-2610 (P7b of #EXP-2408): issue-search.json through the core's
// `issue_index` (the Swift wrapper `IssueIndex`), and the wrapper's deltas.
// Mirrors Android's IssueIndexTest.
final class IssueIndexTests: XCTestCase {
    private struct FixtureCase: Decodable {
        let name: String
        let rows: [FixtureRow]
        let query: String
        let now: String?
        let exclude: [String]?
        let limit: Int?
        let serverHits: [FixtureRow]?
    }

    private struct FixtureRow: Decodable {
        let id: String
        let identifier: String
        let title: String
        let description: String?
        let createdAt: String?
        let updatedAt: String?
        let status: String?
        let creatorName: String?
        let creatorEmail: String?
        let creatorAgentName: String?
        let statusName: String?

        var row: IssueSearch.Row {
            IssueSearch.Row(
                id: id, identifier: identifier, title: title, description: description, createdAt: createdAt,
                updatedAt: updatedAt, status: status, creatorName: creatorName, creatorEmail: creatorEmail,
                creatorAgentName: creatorAgentName, statusName: statusName
            )
        }
    }

    private func cases() throws -> [FixtureCase] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("packages/domain-contract/fixtures/issue-search.json")
        return try JSONDecoder().decode([FixtureCase].self, from: try Data(contentsOf: url))
    }

    /// Every case's local half (the server merge stays Swift) ranks as
    /// `IssueSearch.rank` does, from a fresh index and from one that held the
    /// rows in another order first (every row moved, none re-sent).
    func testFixtureThroughTheIndex() throws {
        let cases = try cases()
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let rows = c.rows.map(\.row)
            let limit = c.limit ?? IssueSearch.defaultLimit
            let exclude = Set(c.exclude ?? [])
            let now = c.now.flatMap(WireTimestamps.parse) ?? Date()
            let expected = IssueSearch.rank(rows, query: c.query, limit: limit, exclude: exclude, now: now).map(\.id)
            let fresh = IssueIndex<IssueSearch.Row>()
            try fresh.sync(rows, projection: { $0 })
            XCTAssertEqual(try fresh.rank(query: c.query, limit: limit, exclude: exclude, now: now).map(\.id), expected, c.name)
            let moved = IssueIndex<IssueSearch.Row>()
            try moved.sync(rows.reversed(), projection: { $0 })
            try moved.sync(rows, projection: { $0 })
            // The core holds the first order (nothing re-sent): equal keys keep it.
            let held = IssueSearch.rank(Array(rows.reversed()), query: c.query, limit: limit, exclude: exclude, now: now).map(\.id)
            XCTAssertEqual(try moved.rank(query: c.query, limit: limit, exclude: exclude, now: now).map(\.id), held, c.name)
        }
    }

    func testDeltasAddChangeRemoveAndReuseTags() throws {
        let a = IssueSearch.Row(id: "a", identifier: "X-1", title: "alpha", createdAt: "2026-11-01T10:00:00.000Z")
        let b = IssueSearch.Row(id: "b", identifier: "X-2", title: "beta", createdAt: "2026-11-02T10:00:00.000Z")
        let c = IssueSearch.Row(id: "c", identifier: "X-3", title: "gamma", createdAt: "2026-11-03T10:00:00.000Z")
        let index = IssueIndex<IssueSearch.Row>()
        try index.sync([a, b], projection: { $0 })
        XCTAssertEqual(try index.rank(query: "").map(\.id), ["b", "a"])
        // One row changes: the new title answers.
        let renamed = IssueSearch.Row(id: "a", identifier: "X-1", title: "omega", createdAt: a.createdAt)
        try index.sync([renamed, b], projection: { $0 })
        XCTAssertEqual(try index.rank(query: "omega").map(\.id), ["a"])
        XCTAssertEqual(try index.rank(query: "alpha").map(\.id), [])
        // One leaves, one arrives (the freed tag is reused).
        try index.sync([renamed, c], projection: { $0 })
        XCTAssertEqual(try index.rank(query: "").map(\.id), ["c", "a"])
        XCTAssertEqual(try index.rank(query: "beta").map(\.id), [])
        // Every row leaves.
        try index.sync([], projection: { $0 })
        XCTAssertEqual(try index.rank(query: "").map(\.id), [])
        try index.sync([b], projection: { $0 })
        XCTAssertEqual(try index.rank(query: "be").map(\.id), ["b"])
    }

    func testLimitsAndExclude() throws {
        let rows = (1...40).map { IssueSearch.Row(id: "i\($0)", identifier: "X-\($0)", title: "row \($0)") }
        let index = IssueIndex<IssueSearch.Row>()
        try index.sync(rows, projection: { $0 })
        XCTAssertEqual(try index.rank(query: "row").count, IssueSearch.defaultLimit)
        XCTAssertEqual(try index.rank(query: "row", limit: .max).count, 40)
        XCTAssertEqual(try index.rank(query: "row", limit: 0), [])
        XCTAssertEqual(try index.rank(query: "row", limit: .max, exclude: ["i1", "i2"]).count, 38)
    }

    /// The values come back, not the projections: a row's value carries what
    /// the projection drops.
    func testRanksTheCallersValues() throws {
        struct Issue: Sendable { let id: String; let identifier: String; let priority: Int }
        let index = IssueIndex<Issue>()
        try index.sync([Issue(id: "a", identifier: "X-1", priority: 3), Issue(id: "b", identifier: "X-2", priority: 1)]) {
            IssueSearch.Row(id: $0.id, identifier: $0.identifier, title: "t")
        }
        XCTAssertEqual(index.value(id: "a")?.priority, 3)
        XCTAssertEqual(index.swiftRank(query: "x-2").map(\.priority), [1])
        XCTAssertEqual(try index.rank(query: "x-2").map(\.priority), [1])
    }
}
