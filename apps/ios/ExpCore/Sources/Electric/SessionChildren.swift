import Foundation
import GRDB
import os

private let logger = Logger(subsystem: "at.exponential", category: "SessionChildren")

// #EXP-2744: the session tree's CHILDREN load on demand (web
// `lib/session-children.ts`). The roots sync whole from `session-roots`;
// `sessions` is read `log=changes_only` (the stream: inserts land, updates
// reach only the rows this install holds) plus subset snapshots of it:
// * the live children (`ended_at IS NULL`), each time the stream starts fresh;
// * a tree (`root_id = X`) when its chat opens;
// * rows by id (a link, a wait, a notification, a preview).
// Both write the ONE local `sessions` table every reader already reads: a
// row is there while either source wrote it.

/// One subset snapshot of `/api/shapes/sessions`.
public enum SessionSubset: Hashable, Sendable {
    case liveChildren
    case tree(rootId: String)
    /// Sorted and unique (`SessionSubset.rows(_:)`).
    case ids([String])

    /// The ids subset of `ids` (sorted, unique, empty ones dropped); nil = none.
    public static func rows(_ ids: [String]) -> SessionSubset? {
        let unique = Set(ids.filter { !$0.isEmpty }).sorted()
        return unique.isEmpty ? nil : .ids(unique)
    }

    /// The `subset__*` predicate over the shape's own columns, values bound.
    var predicate: (sql: String, params: [String]) {
        switch self {
        case .liveChildren:
            return (#""parent_id" IS NOT NULL AND "ended_at" IS NULL"#, [])
        case let .tree(rootId):
            return (#""root_id" = $1 AND "parent_id" IS NOT NULL"#, [rootId])
        case let .ids(ids):
            let slots = ids.indices.map { "$\($0 + 1)" }.joined(separator: ", ")
            return (#""id" IN ("# + slots + ")", ids)
        }
    }

    /// The request's query: a snapshot of the subset only, never the log.
    public var queryItems: [URLQueryItem] {
        let (sql, params) = predicate
        var query = [
            URLQueryItem(name: "offset", value: "-1"),
            URLQueryItem(name: "log", value: "changes_only"),
            URLQueryItem(name: "subset__where", value: sql),
        ]
        if !params.isEmpty {
            let object = Dictionary(uniqueKeysWithValues: params.enumerated().map { ("\($0.offset + 1)", $0.element) })
            let data = (try? JSONSerialization.data(withJSONObject: object, options: .sortedKeys)) ?? Data("{}".utf8)
            query.append(URLQueryItem(name: "subset__params", value: String(decoding: data, as: UTF8.self)))
        }
        if case let .ids(ids) = self {
            query.append(URLQueryItem(name: "subset__limit", value: "\(ids.count)"))
        }
        return query
    }

    /// Writes a snapshot's `rows` into the local store and returns the ids
    /// to read again by id. `touched` = the ids the streams wrote (or
    /// skipped) while the snapshot was in flight: the snapshot may be older
    /// than them, so each returned one is read again, and none is deleted.
    /// What the store holds in the subset but the snapshot lacks: a tree's
    /// is gone (a row never changes trees), an id's is gone, a live child's
    /// may have ended since: read again by id.
    func apply(_ rows: [SessionEntity], touched: Set<String>, db: Database) throws -> [String] {
        for row in rows { try row.save(db) }
        let returned = Set(rows.map(\.id))
        let missing: [String]
        switch self {
        case .liveChildren:
            missing = try String.fetchAll(
                db, sql: #"SELECT "id" FROM "sessions" WHERE "parent_id" IS NOT NULL AND "ended_at" IS NULL"#
            )
        case let .tree(rootId):
            missing = try String.fetchAll(
                db, sql: #"SELECT "id" FROM "sessions" WHERE "root_id" = ? AND "parent_id" IS NOT NULL"#,
                arguments: [rootId]
            )
        case let .ids(ids):
            missing = ids
        }
        let stale = missing.filter { !returned.contains($0) && !touched.contains($0) }
        var recheck = returned.intersection(touched)
        if case .liveChildren = self {
            recheck.formUnion(stale)
        } else if !stale.isEmpty {
            try SessionEntity.deleteAll(db, keys: stale)
        }
        return recheck.sorted()
    }
}

/// The subset loads of every signed-in account (`SyncManager` configures it
/// and feeds it the streams; any screen asks it for rows).
public final class SessionChildren: @unchecked Sendable {
    public static let shared = SessionChildren()
    static let path = "/api/shapes/sessions"
    /// A tree re-read after a fresh stream: the newest opened ones.
    private static let keptTrees = 6
    /// Re-reads of rows the streams touched mid-snapshot, per load.
    private static let rechecks = 2

    private let lock = NSLock()
    private var auth: AuthRepository?
    private var db: DatabaseManager?
    /// Cookie-less like every shape read (`makeShapeSession`).
    private let session = makeShapeSession()
    private var inflight: [String: Task<Bool, Never>] = [:]
    /// The ids the streams touched, per load in flight.
    private var watches: [UUID: (accountId: String, ids: Set<String>)] = [:]
    /// Trees loaded since the account's stream last started fresh (the
    /// stream keeps them current from there), newest last.
    private var trees: [String: [String]] = [:]

    init() {}

    public func configure(auth: AuthRepository, db: DatabaseManager) {
        lock.withLock {
            self.auth = auth
            self.db = db
        }
    }

    // MARK: - What screens ask for

    /// Loads `sessionId`'s row (when this install lacks it) and every
    /// session of its tree, once per fresh stream; true once they are here.
    @discardableResult
    public func openTree(accountId: String, sessionId: String) async -> Bool {
        guard !sessionId.isEmpty, let pool = pool(accountId) else { return false }
        var row = try? await pool.read { try SessionEntity.fetchOne($0, key: sessionId) }
        if row == nil {
            await load(accountId: accountId, .ids([sessionId]))
            row = try? await pool.read { try SessionEntity.fetchOne($0, key: sessionId) }
        }
        let rootId = row.map { $0.rootId.isEmpty ? $0.id : $0.rootId } ?? sessionId
        let loaded = lock.withLock { trees[accountId]?.contains(rootId) ?? false }
        if loaded { return true }
        let done = await load(accountId: accountId, .tree(rootId: rootId))
        if done {
            lock.withLock {
                var list = (trees[accountId] ?? []).filter { $0 != rootId }
                list.append(rootId)
                trees[accountId] = Array(list.suffix(Self.keptTrees))
            }
        }
        return done
    }

    /// Loads the rows `ids` names that this install lacks; true once they
    /// are here (or gone).
    @discardableResult
    public func ensure(accountId: String, ids: [String]) async -> Bool {
        guard let pool = pool(accountId) else { return false }
        let wanted = Set(ids.filter { !$0.isEmpty })
        guard !wanted.isEmpty else { return true }
        let held = (try? await pool.read { db in
            try String.fetchAll(db, sql: #"SELECT "id" FROM "sessions" WHERE "id" IN (\#(wanted.map { _ in "?" }.joined(separator: ",")))"#,
                                arguments: StatementArguments(Array(wanted)))
        }) ?? []
        guard let subset = SessionSubset.rows(Array(wanted.subtracting(held))) else { return true }
        return await load(accountId: accountId, subset)
    }

    // MARK: - What the streams say

    /// The account's `sessions` stream started over (a first launch, a
    /// rotated shape): what it carried before is unknown, so the live
    /// children and the open trees load again.
    func streamStarted(accountId: String) async {
        let open = lock.withLock { trees.removeValue(forKey: accountId) ?? [] }
        await load(accountId: accountId, .liveChildren)
        for rootId in open.reversed() {
            _ = await openTree(accountId: accountId, sessionId: rootId)
        }
    }

    /// The ids a stream batch writes, before it writes them.
    func streamTouched(accountId: String, ids: [String]) {
        guard !ids.isEmpty else { return }
        lock.withLock {
            for (key, watch) in watches where watch.accountId == accountId {
                watches[key]?.ids.formUnion(ids)
            }
        }
    }

    // MARK: - Loads

    /// One subset, shared by every caller asking for it at once.
    @discardableResult
    public func load(accountId: String, _ subset: SessionSubset) async -> Bool {
        let key = "\(accountId)|\(subset)"
        let task = lock.withLock { () -> Task<Bool, Never> in
            if let running = inflight[key] { return running }
            let task = Task { [weak self] () -> Bool in
                guard let self else { return false }
                defer { self.lock.withLock { _ = self.inflight.removeValue(forKey: key) } }
                return await self.run(accountId: accountId, subset)
            }
            inflight[key] = task
            return task
        }
        return await task.value
    }

    private func run(accountId: String, _ subset: SessionSubset) async -> Bool {
        var next: SessionSubset? = subset
        var round = 0
        while let current = next, round <= Self.rechecks {
            round += 1
            do {
                let recheck = try await fetchAndApply(accountId: accountId, current)
                next = SessionSubset.rows(recheck)
            } catch is CancellationError {
                return false
            } catch {
                logger.warning("subset \(String(describing: current), privacy: .public) failed: \(error.localizedDescription)")
                SyncDebug.shared.log("[session-children] ERR \(error.localizedDescription)")
                return round > 1
            }
        }
        return true
    }

    private func fetchAndApply(accountId: String, _ subset: SessionSubset) async throws -> [String] {
        guard let (url, token) = endpoint(accountId), let pool = pool(accountId),
              var components = URLComponents(string: url)
        else { throw URLError(.userAuthenticationRequired) }
        components.queryItems = subset.queryItems
        guard let requestUrl = components.url else { throw URLError(.badURL) }
        var request = URLRequest(url: requestUrl)
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue(AppConstants.clientVersionHeaderValue, forHTTPHeaderField: "x-client-version")
        request.cachePolicy = .reloadIgnoringLocalAndRemoteCacheData

        let watch = UUID()
        lock.withLock { watches[watch] = (accountId, []) }
        defer { lock.withLock { _ = watches.removeValue(forKey: watch) } }
        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            throw URLError(.badServerResponse)
        }
        let rows = try SubsetSnapshot.rows(data, as: SessionEntity.self)
        SyncDebug.shared.log("[session-children] \(rows.count) rows, \(data.count)B")
        return try await pool.write { db in
            // Read the touched ids INSIDE the write: a stream batch notes its
            // ids before it writes, so one serialized before this write is in.
            let touched = self.lock.withLock { self.watches[watch]?.ids ?? [] }
            return try subset.apply(rows, touched: touched, db: db)
        }
    }

    private func endpoint(_ accountId: String) -> (String, String)? {
        guard let account = lock.withLock({ auth })?.accounts.first(where: { $0.id == accountId }),
              let token = account.token else { return nil }
        return (account.instanceUrl.trimmingCharacters(in: CharacterSet(charactersIn: "/")) + Self.path, token)
    }

    private func pool(_ accountId: String) -> DatabasePool? {
        try? lock.withLock({ db })?.pool(forAccountId: accountId)
    }
}

/// The inserts of an Electric subset snapshot body (`{metadata, data:
/// [...]}`, or a bare message array), decoded as the shape loop decodes them.
enum SubsetSnapshot {
    static func rows<T: Decodable>(_ body: Data, as type: T.Type) throws -> [T] {
        let parsed = try JSONSerialization.jsonObject(with: body)
        let items: [Any]
        if let object = parsed as? [String: Any], let data = object["data"] as? [Any] {
            items = data
        } else if let array = parsed as? [Any] {
            items = array
        } else {
            throw URLError(.cannotParseResponse)
        }
        return items.compactMap { item in
            guard let message = item as? [String: Any] else { return nil }
            let operation = (message["headers"] as? [String: Any])?["operation"] as? String
            if let operation, operation != "insert" { return nil }
            guard let value = message["value"] as? [String: Any],
                  let json = try? JSONSerialization.data(withJSONObject: value) else { return nil }
            return try? JSONDecoder().decode(T.self, from: json)
        }
    }
}

/// The row id of an Electric key (`"public"."sessions"/"<id>"`).
func electricKeyId(_ key: String) -> String? {
    guard let last = key.split(separator: "/").last else { return nil }
    let id = last.trimmingCharacters(in: CharacterSet(charactersIn: "\""))
    return id.isEmpty ? nil : id
}
