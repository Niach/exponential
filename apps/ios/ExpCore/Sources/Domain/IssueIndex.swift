import Foundation

/// #EXP-2610 (P7b of #EXP-2408): the issue search's pool, held by the shared
/// core (domain-ffi `issue_index`, Android's `IssueIndex` from #EXP-2562).
/// The core keeps every row prepared once (lowercased, word-split,
/// timestamps parsed); `sync` sends only the rows that changed since its
/// last call, and `rank` is ONE call per keystroke: the query goes in, the
/// ranked rows' tags come back.
///
/// Same answer as `IssueSearch.rank` over the synced rows (issue-search.json
/// replays through the index: domain-ffi `tests_issue.rs`, `IssueIndexTests`).
///
/// Every call reaches Rust: make them OFF the main thread. The handle is made
/// by the first `sync` / `rank` (never by `init`, which the main actor may
/// run) and dropped on a background queue. Thread-safe.
///
/// Until a `sync` has landed (or when one fails) the owner answers with the
/// Swift engine, `IssueSearch.Index`; `swiftRank` is that engine over the
/// rows held here, for a `rank` that fails.
public final class IssueIndex<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    /// 0 = not made yet, -1 = dropped.
    private var handle: Int64 = 0

    /// Held rows by tag (a tag of a row that left is reused).
    private var values: [T?] = []
    private var rows: [IssueSearch.Row?] = []
    private var tags: [String: Int32] = [:]
    private var free: [Int32] = []
    private var synced = false

    public init() {}

    deinit {
        let made = handle
        guard made > 0 else { return }
        DispatchQueue.global(qos: .utility).async { _ = try? issueIndexDrop(handle: made) }
    }

    /// Under `lock`.
    private func made() throws -> Int64 {
        if handle == 0 { handle = try issueIndexNew() }
        return handle
    }

    /// Makes the core's pool exactly `values` as `projection` reads them
    /// (only the changed rows cross; a repeated id keeps its first row).
    public func sync(_ values: [T], projection: (T) -> IssueSearch.Row) throws {
        lock.lock()
        defer { lock.unlock() }
        let whole = !synced
        // A failure leaves the core unknown: the next call resends every row.
        synced = false
        do {
            if let patch = patch(values, projection, whole: whole) { _ = try issueIndexApply(handle: made(), patch: patch) }
        } catch DcError.Stale {
            if let patch = patch(values, projection, whole: true) { _ = try issueIndexApply(handle: made(), patch: patch) }
        }
        synced = true
    }

    private func patch(_ next: [T], _ projection: (T) -> IssueSearch.Row, whole: Bool) -> DcSearchIssuesPatch? {
        if whole {
            values.removeAll(keepingCapacity: true)
            rows.removeAll(keepingCapacity: true)
            tags.removeAll(keepingCapacity: true)
            free.removeAll()
        }
        var changed: [DcSearchIssue] = []
        var seen = Set<String>(minimumCapacity: next.count)
        for value in next {
            let row = projection(value)
            guard seen.insert(row.id).inserted else { continue }
            if let tag = tags[row.id] {
                let at = Int(tag)
                values[at] = value
                if rows[at] != row {
                    rows[at] = row
                    changed.append(Self.core(row, tag: tag))
                }
            } else {
                let tag: Int32
                if let reused = free.popLast() {
                    tag = reused
                    values[Int(tag)] = value
                    rows[Int(tag)] = row
                } else {
                    tag = Int32(values.count)
                    values.append(value)
                    rows.append(row)
                }
                tags[row.id] = tag
                changed.append(Self.core(row, tag: tag))
            }
        }
        // Every held id is still here unless fewer of them came back.
        let removed = tags.count == seen.count ? [] : tags.keys.filter { !seen.contains($0) }
        for id in removed {
            guard let tag = tags.removeValue(forKey: id) else { continue }
            values[Int(tag)] = nil
            rows[Int(tag)] = nil
            free.append(tag)
        }
        if !whole && changed.isEmpty && removed.isEmpty { return nil }
        return DcSearchIssuesPatch(reset: whole, rows: changed, removed: removed)
    }

    /// The synced row with this id.
    public func value(id: String) -> T? {
        lock.lock()
        defer { lock.unlock() }
        return tags[id].flatMap { values[Int($0)] }
    }

    /// `IssueSearch.rank` over the synced rows (call `sync` first).
    public func rank(
        query: String,
        limit: Int = IssueSearch.defaultLimit,
        exclude: Set<String> = [],
        now: Date = Date()
    ) throws -> [T] {
        // A limit of 0 asks for nothing (the core reads `<= 0` as uncapped).
        guard limit > 0 else { return [] }
        lock.lock()
        defer { lock.unlock() }
        let tags = try issueIndexRank(handle: made(), query: DcIssueRankQuery(
            query: query,
            limit: limit >= Int(Int32.max) ? 0 : Int32(limit),
            exclude: Array(exclude),
            nowMs: Int64((now.timeIntervalSince1970 * 1000).rounded(.down))
        ))
        var out: [T] = []
        out.reserveCapacity(tags.count)
        for tag in tags where tag >= 0 && Int(tag) < values.count {
            if let value = values[Int(tag)] { out.append(value) }
        }
        return out
    }

    /// The Swift engine over the rows held here (a `rank` that failed).
    public func swiftRank(
        query: String,
        limit: Int = IssueSearch.defaultLimit,
        exclude: Set<String> = [],
        now: Date = Date()
    ) -> [T] {
        lock.lock()
        let held = zip(values, rows).compactMap { value, row in value.flatMap { v in row.map { (v, $0) } } }
        lock.unlock()
        return IssueSearch.rank(held, query: query, limit: limit, exclude: exclude, now: now, projection: { $0.1 }).map(\.0)
    }

    private static func core(_ r: IssueSearch.Row, tag: Int32) -> DcSearchIssue {
        DcSearchIssue(
            tag: tag, id: r.id, identifier: r.identifier, title: r.title, description: r.description,
            createdAt: r.createdAt, updatedAt: r.updatedAt, status: r.status, statusName: r.statusName,
            creatorName: r.creatorName, creatorEmail: r.creatorEmail, creatorAgentName: r.creatorAgentName
        )
    }
}
