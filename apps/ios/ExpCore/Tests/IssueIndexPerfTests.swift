import Foundation
import GRDB
import XCTest
@testable import ExpCore

// #EXP-2610 (P7b of #EXP-2408): the issue search as the phone pays it, the
// Swift engine beside `IssueIndex` (the core's `issue_index`) on the same
// rows. ×1 = 1,000 issues, ×5 = 5,000; each row has a 2-8 sentence
// description, a status, a creator and Unicode. The Swift side is what the
// app runs today: the Search screen's prepared pool (`IssueSearch.Index`,
// rebuilt per snapshot reusing unchanged rows) and the `#` sheet's SQL
// pre-pass (identifier / title LIKE, 300 rows) + a one-shot rank, no limit.
// Scenarios: `typing` (`c` … `cart thumb`, limit 30, one sample per
// keystroke), `hash` (the `#` sheet: `c` … `cart`, no limit, title and
// identifier only), `nomatch` (reads every description), `filters`
// (`by:ann is:open page`), `empty` (recent work), `change` (one issue
// changes in a fresh snapshot, then a rank), `hashsync` (swift: the `#`
// sheet opening, the empty query; core: what a held `#` pool adds per
// synced change, a re-fetch of every slim row + the sync), `cold` (the first search: build
// or fill, then a rank). Warm (10 discarded rounds), n = 40, Swift and core
// interleaved with the order alternating per round; prints
// `PERF <name> swift|core median p95` in µs.
// Opt-in: EXP_DOMAIN_PERF=1 (on the simulator TEST_RUNNER_EXP_DOMAIN_PERF=1),
// a Release build.
final class IssueIndexPerfTests: XCTestCase {
    override func setUpWithError() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["EXP_DOMAIN_PERF"] == "1", "EXP_DOMAIN_PERF=1 runs the perf table")
    }

    static let now = Date(timeIntervalSince1970: 1_796_644_800) // 2026-12-07T12:00:00Z

    nonisolated(unsafe) static let formatter: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    static let vocabulary = [
        "cart", "checkout", "thumbnail", "café", "page", "menu", "sync", "crash", "login", "search", "board", "session",
        "über", "naïve", "résumé", "upload", "image", "theme", "dark", "mode", "token", "badge", "list", "scroll",
        "keyboard", "offline", "retry", "payment", "order", "invoice", "email", "notification", "push", "widget",
        "filter", "sort", "label", "status", "member", "invite", "日本", "straße", "emoji", "🙂", "render", "layout",
    ]
    static let statuses = ["backlog", "todo", "in_progress", "in_review", "done", "cancelled", "duplicate"]
    static let statusNames = ["Backlog", "Todo", "In Progress", "In Review", "Done", "Cancelled", "Duplicate"]
    static let members: [String: (name: String, email: String)] = [
        "u1": ("Ann Lee", "ann@x.at"), "u2": ("Bo Park", "bo@x.at"), "u3": ("Chris Müller", "chris@x.at"),
    ]
    static let agents = ["a1": "Coder", "a2": "Triage"]

    /// A deterministic generator (the same rows every run).
    struct Rng {
        var state: UInt64
        mutating func next(_ n: Int) -> Int {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((state >> 33) % UInt64(n))
        }
    }

    static func sentence(_ rng: inout Rng) -> String {
        let words = (0..<(4 + rng.next(8))).map { _ in vocabulary[rng.next(vocabulary.count)] }
        return words.joined(separator: " ").capitalized + "."
    }

    static func issues(_ count: Int, seed: UInt64 = 42) -> [IssueEntity] {
        var rng = Rng(state: seed)
        let base = now.timeIntervalSince1970
        return (0..<count).map { i in
            let s = rng.next(statuses.count)
            let created = base - Double(i) * 3_600 - Double(rng.next(3_600))
            let title = (0..<(2 + rng.next(5))).map { _ in vocabulary[rng.next(vocabulary.count)] }.joined(separator: " ")
            let description = (0..<(2 + rng.next(7))).map { _ in sentence(&rng) }.joined(separator: " ")
            return IssueEntity(
                id: "issue-\(i)", boardId: "b1", number: i + 1, identifier: "EXP-\(i + 1)", title: title.capitalized,
                description: i % 9 == 4 ? nil : description, status: statuses[s], statusId: "s\(s)", priority: "medium",
                assigneeId: nil, creatorId: i % 5 == 3 ? nil : "u\(1 + i % 3)", source: nil, dueDate: nil, sortOrder: nil,
                completedAt: nil, duplicateOfId: nil,
                createdAt: formatter.string(from: Date(timeIntervalSince1970: created)),
                updatedAt: formatter.string(from: Date(timeIntervalSince1970: created + Double(rng.next(86_400)))),
                creatorAgentId: i % 5 == 3 ? "a\(1 + i % 2)" : nil
            )
        }
    }

    /// The Search screen's projection (`SearchViewModel`).
    static func searchRow(_ issue: IssueEntity) -> IssueSearch.Row {
        let member = issue.creatorId.flatMap { members[$0] }
        return issue.searchRow(
            creatorName: member?.name,
            creatorEmail: member?.email,
            creatorAgentName: issue.creatorAgentId.flatMap { agents[$0] },
            statusName: issue.statusId.flatMap { Int($0.dropFirst()) }.map { statusNames[$0] }
        )
    }

    /// The `#` sheet's projection (title and identifier only, as its SQL
    /// pre-pass filters).
    static func hashRow(_ issue: IssueEntity) -> IssueSearch.Row {
        IssueSearch.Row(
            id: issue.id, identifier: issue.identifier ?? "", title: issue.title, description: nil,
            createdAt: issue.createdAt, updatedAt: issue.updatedAt, status: issue.status
        )
    }

    /// One row changed in a re-fetched snapshot.
    static func changed(_ issues: [IssueEntity], round k: Int) -> [IssueEntity] {
        var next = issues
        let i = (k * 7_919) % issues.count
        let old = issues[i]
        next[i] = IssueEntity(
            id: old.id, boardId: old.boardId, number: old.number, identifier: old.identifier,
            title: "\(old.title) \(vocabulary[k % vocabulary.count]) \(k)", description: old.description,
            status: old.status, statusId: old.statusId, priority: old.priority, assigneeId: old.assigneeId,
            creatorId: old.creatorId, source: nil, dueDate: nil, sortOrder: nil, completedAt: nil, duplicateOfId: nil,
            createdAt: old.createdAt, updatedAt: formatter.string(from: now.addingTimeInterval(Double(k))),
            creatorAgentId: old.creatorAgentId
        )
        return next
    }

    static let typing = ["c", "ca", "car", "cart", "cart t", "cart th", "cart thu", "cart thumb"]
    static let hashTyping = ["c", "ca", "car", "cart"]

    // MARK: - the `#` sheet's SQL pre-pass (IssueRefLookup.menu, one team)

    static func database(_ issues: [IssueEntity]) throws -> DatabaseQueue {
        let queue = try DatabaseQueue()
        try queue.write { db in
            try db.execute(sql: "CREATE TABLE boards (id TEXT PRIMARY KEY, team_id TEXT NOT NULL)")
            try db.execute(sql: """
                CREATE TABLE issues (id TEXT PRIMARY KEY, board_id TEXT NOT NULL, identifier TEXT, title TEXT NOT NULL,
                status TEXT, status_id TEXT, created_at TEXT, updated_at TEXT)
                """)
            try db.execute(sql: "INSERT INTO boards VALUES ('b1', 't1')")
            for issue in issues {
                try db.execute(
                    sql: "INSERT INTO issues VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    arguments: [issue.id, issue.boardId, issue.identifier, issue.title, issue.status, issue.statusId, issue.createdAt, issue.updatedAt]
                )
            }
        }
        return queue
    }

    static func hashMenu(_ queue: DatabaseQueue, _ query: String) throws -> [String] {
        try queue.read { db in
            let tokens = IssueSearch.tokens(query)
            var sql = """
                SELECT i.id, i.identifier, i.title, i.status, i.status_id, i.created_at, i.updated_at, p.team_id
                FROM issues i JOIN boards p ON p.id = i.board_id WHERE p.team_id = ?
                """
            var arguments = ["t1"]
            for token in tokens {
                sql += "\n  AND (i.identifier LIKE ? ESCAPE '\\' OR i.title LIKE ? ESCAPE '\\')"
                arguments += ["%\(token)%", "%\(token)%"]
            }
            sql += tokens.isEmpty ? "\nORDER BY i.created_at DESC\nLIMIT 300" : "\nORDER BY i.updated_at DESC\nLIMIT 300"
            let rows = try Row.fetchAll(db, sql: sql, arguments: StatementArguments(arguments))
            return IssueSearch.rank(rows, query: query, limit: Int.max, exclude: [], now: now) { row in
                let identifier: String? = row["identifier"]
                return IssueSearch.Row(
                    id: row["id"], identifier: identifier ?? "", title: row["title"], description: nil,
                    createdAt: row["created_at"], updatedAt: row["updated_at"], status: row["status"]
                )
            }.map { $0["id"] }
        }
    }

    // MARK: - the table

    func testPerfTable() throws {
        for scale in [1, 5] {
            try table(scale: scale)
        }
    }

    private func table(scale: Int) throws {
        let issues = Self.issues(1_000 * scale)
        let tag = "x\(scale)"
        let index = IssueSearch.Index(issues, projection: Self.searchRow)
        let core = IssueIndex<IssueEntity>()
        try core.sync(issues, projection: Self.searchRow)

        // Equality first: the core answers what the Swift engine answers.
        for query in Self.typing + ["zzqx", "by:ann is:open page", "", "status:review café", "created:<2026-11-20 sync"] {
            for limit in [IssueSearch.defaultLimit, Int.max] {
                XCTAssertEqual(
                    try core.rank(query: query, limit: limit, now: Self.now).map(\.id),
                    index.rank(query: query, limit: limit, now: Self.now).map(\.id),
                    "\(tag) \(query) \(limit)"
                )
            }
        }

        func perKeystroke(_ name: String, _ queries: [String], limit: Int) throws {
            try pair("\(name) \(tag)", prepare: { _ in () },
                     swift: { _ in for q in queries { sample { _ = index.rank(query: q, limit: limit, now: Self.now) } } },
                     core: { _ in for q in queries { try sample { _ = try core.rank(query: q, limit: limit, now: Self.now) } } })
        }
        try perKeystroke("typing", Self.typing, limit: IssueSearch.defaultLimit)
        try perKeystroke("unlimited", ["ca", "cart"], limit: Int.max)
        try perKeystroke("nomatch", ["zzqx"], limit: IssueSearch.defaultLimit)
        try perKeystroke("filters", ["by:ann is:open page"], limit: IssueSearch.defaultLimit)
        try perKeystroke("empty", [""], limit: IssueSearch.defaultLimit)

        // The `#` sheet as iOS runs it (SQL pre-pass + rank) vs a held pool of
        // the same title / identifier rows.
        let queue = try Self.database(issues)
        let hash = IssueIndex<IssueEntity>()
        try hash.sync(issues, projection: Self.hashRow)
        for q in Self.hashTyping {
            let viaSql = try Self.hashMenu(queue, q)
            let viaCore = try hash.rank(query: q, limit: Int.max, now: Self.now).map(\.id)
            // The pre-pass caps at 300 rows; the held pool ranks them all.
            XCTAssertTrue(Set(viaSql).isSubset(of: Set(viaCore)), "\(tag) # \(q)")
        }
        try pair("hash \(tag)", prepare: { _ in () },
                 swift: { _ in for q in Self.hashTyping { try sample { _ = try Self.hashMenu(queue, q) } } },
                 core: { _ in for q in Self.hashTyping { try sample { _ = try hash.rank(query: q, limit: Int.max, now: Self.now).map(\.id) } } })

        // What a held `#` pool would add per synced change: re-fetching the
        // slim rows (the pre-pass's columns, every issue) and syncing them.
        var round = 0
        try pair("hashsync \(tag)", prepare: { _ in () },
                 swift: { _ in try sample { _ = try Self.hashMenu(queue, "") } },
                 core: { _ in
                     round += 1
                     try queue.write { try $0.execute(sql: "UPDATE issues SET title = title || ' x' WHERE id = ?", arguments: ["issue-\(round % issues.count)"]) }
                     try sample {
                         let slim = try queue.read { db in
                             try Row.fetchAll(db, sql: "SELECT i.id, i.identifier, i.title, i.status, i.status_id, i.created_at, i.updated_at, p.team_id FROM issues i JOIN boards p ON p.id = i.board_id")
                         }
                         try hash.sync(slim.map { row in
                             IssueEntity(
                                 id: row["id"], boardId: "b1", number: nil, identifier: row["identifier"], title: row["title"],
                                 description: nil, status: row["status"], statusId: row["status_id"], priority: "medium",
                                 assigneeId: nil, creatorId: nil, source: nil, dueDate: nil, sortOrder: nil, completedAt: nil,
                                 duplicateOfId: nil, createdAt: row["created_at"], updatedAt: row["updated_at"]
                             )
                         }, projection: Self.hashRow)
                     }
                 })

        // One issue changes (a fresh snapshot: every row a new value) + a rank.
        var swiftPool = index
        try pair("change \(tag)", prepare: { k in Self.changed(issues, round: k) },
                 swift: { next in
                     try sample {
                         swiftPool = IssueSearch.Index(next, reusing: swiftPool, projection: Self.searchRow)
                         _ = swiftPool.rank(query: "cart", now: Self.now)
                     }
                 },
                 core: { next in
                     try sample {
                         try core.sync(next, projection: Self.searchRow)
                         // SearchViewModel's id lookup for the server merge.
                         _ = Dictionary(next.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
                         _ = try core.rank(query: "cart", now: Self.now)
                     }
                 })

        // The first search: build / fill, then one rank.
        try pair("cold \(tag)", warm: 3, n: 20, prepare: { _ in () },
                 swift: { _ in
                     try sample { _ = IssueSearch.Index(issues, projection: Self.searchRow).rank(query: "cart", now: Self.now) }
                 },
                 core: { _ in
                     try sample {
                         let fresh = IssueIndex<IssueEntity>()
                         try fresh.sync(issues, projection: Self.searchRow)
                         _ = Dictionary(issues.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
                         _ = try fresh.rank(query: "cart", now: Self.now)
                     }
                 })
    }

    // MARK: - timing

    private var current: [Double]?

    /// Times `body` into the running side's samples.
    private func sample(_ body: () throws -> Void) rethrows {
        let start = DispatchTime.now().uptimeNanoseconds
        try body()
        current?.append(Double(DispatchTime.now().uptimeNanoseconds - start) / 1000)
    }

    private static func stats(_ values: [Double]) -> (median: Double, p95: Double) {
        let s = values.sorted(), n = s.count
        return (s[n / 2], s[min(n - 1, Int((Double(n) * 0.95).rounded(.up)) - 1)])
    }

    /// `prepare(k)` builds round k's input (untimed); `swift` and `core` run
    /// on it in alternating order, each `sample` timed.
    private func pair<Input>(
        _ name: String, warm: Int = 10, n: Int = 40, prepare: (Int) -> Input,
        swift: (Input) throws -> Void, core: (Input) throws -> Void
    ) throws {
        var swiftSamples: [Double] = [], coreSamples: [Double] = []
        for k in 0..<(warm + n) {
            let input = prepare(k)
            func run(_ body: (Input) throws -> Void, into samples: inout [Double]) throws {
                current = []
                try body(input)
                if k >= warm { samples += current ?? [] }
                current = nil
            }
            if k % 2 == 0 {
                try run(swift, into: &swiftSamples)
                try run(core, into: &coreSamples)
            } else {
                try run(core, into: &coreSamples)
                try run(swift, into: &swiftSamples)
            }
        }
        let s = Self.stats(swiftSamples), c = Self.stats(coreSamples)
        print(String(format: "PERF %@ swift %.0f %.0f core %.0f %.0f", name, s.median, s.p95, c.median, c.p95))
    }
}
