import Foundation
import GRDB

/// #EDE-114: the synced `messages` of every chat, OPENED with the tree key
/// (sealed-content.json); a row whose key is not here yet is stored with
/// `body: null` and opened again when a key arrives (and every
/// `lockedRetry`). Taken in a few seconds after the table moved, in ARRIVAL
/// order (chat-store.json MESSAGES BY ARRIVAL, #EXP-2032): the mark is the
/// highest `messages` rowid taken, read inclusive, so a row that syncs later
/// with an older `createdAt` is still stored. The sync writes rows with
/// GRDB's `save` (UPDATE, else INSERT): an insert gets a new rowid at the end,
/// an update keeps its rowid; a refetch (`mustRefetch` empties the table)
/// refills it from rowid 1, below the mark, so a mark above `MAX(rowid)`
/// starts over.
extension ChatStoreHub {
    /// A synced message as the store keeps it (nil = it belongs to no chat).
    public static func storedMessage(_ row: MessageEntity, opener: SealedOpener) -> [String: Any]? {
        guard let sessionId = row.sessionId, !sessionId.isEmpty, let createdAt = ChatStoreWire.isoMs(row.createdAt) else { return nil }
        let rootId = row.rootId.isEmpty ? sessionId : row.rootId
        let body: Any
        if SealedEnvelope.isFileBody(row.body) {
            // #EXP-2969: the text alone; its files' names stay out of the store.
            let opened = opener.crypto.openFileBody(row.body, row: row.sealedRow, keys: opener.ring.keys(rootId: rootId))
            body = opened.status.isReadable ? (opened.text ?? "") as Any : NSNull()
        } else if SealedEnvelope.isSealedBody(row.body) {
            let opened = opener.crypto.openBody(row.body, keys: opener.ring.keys(rootId: rootId))
            body = opened.status.isReadable ? (opened.text ?? "") as Any : NSNull()
        } else {
            body = row.body
        }
        return [
            "id": row.id, "rootId": rootId, "sessionId": sessionId,
            "authorKind": row.authorKind, "body": body, "createdAt": createdAt,
        ]
    }

    static func messagesJson(_ rows: [[String: Any]]) -> String? {
        guard !rows.isEmpty, let data = try? JSONSerialization.data(withJSONObject: rows) else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// Watches the account's `messages` table (writes only, never reads).
    func startMessages(accountId: String) {
        guard let pool = try? lock.withLock({ db })?.pool(forAccountId: accountId) else { return }
        let observer = DatabaseRegionObservation(tracking: Table("messages"))
            .start(in: pool, onError: { _ in }, onChange: { [weak self] _ in
                self?.scheduleMessages(accountId: accountId, after: ChatStoreHub.messagesDebounce)
            })
        lock.withLock { messageObservers[accountId] = observer }
    }

    func scheduleMessages(accountId: String, after delay: DispatchTimeInterval) {
        let first = lock.withLock { messagesScheduled.insert(accountId).inserted }
        guard first else { return }
        let generation = generation(accountId: accountId)
        queue.asyncAfter(deadline: .now() + delay) { [self] in
            lock.withLock { _ = messagesScheduled.remove(accountId) }
            guard self.generation(accountId: accountId) == generation else { return }
            catchUpMessages(accountId: accountId)
        }
    }

    /// A key arrived: the still-sealed messages are opened again.
    func keysChanged() {
        let open = lock.withLock { () -> [String] in
            lockedTriedAt = [:]
            return Array(stores.keys)
        }
        for accountId in open { scheduleMessages(accountId: accountId, after: .seconds(1)) }
    }

    /// The synced messages since the mark (on the writer queue), then (when
    /// due) the ones stored sealed, opened again.
    func catchUpMessages(accountId: String) {
        let (db, opener) = lock.withLock { (self.db, self.opener) }
        guard let store = store(accountId: accountId), let pool = try? db?.pool(forAccountId: accountId) else { return }
        // The old `createdAt` mark (another key) is never read: the first
        // pass takes every row once (latest wins by id).
        var mark = Int64((try? store.meta(key: Self.messagesMark)) ?? nil ?? "") ?? 0
        let top = (try? pool.read { db in try Int64.fetchOne(db, sql: "SELECT MAX(rowid) FROM messages") }) ?? nil ?? 0
        if mark > top { mark = 0 }
        while true {
            let since = mark
            let rows = (try? pool.read { db in
                try Row.fetchAll(
                    db,
                    sql: "SELECT rowid AS _rowid, * FROM messages WHERE rowid >= ? AND session_id IS NOT NULL AND session_id != '' ORDER BY rowid LIMIT ?",
                    arguments: [since, Self.messagesChunk]
                )
            }) ?? []
            let messages = rows.compactMap { try? MessageEntity(row: $0) }
            if let json = Self.messagesJson(messages.compactMap { Self.storedMessage($0, opener: opener) }) {
                guard (try? store.putMessages(messagesJson: json)) != nil else { return }
            }
            let newest = rows.compactMap { $0["_rowid"] as Int64? }.max() ?? since
            guard newest > mark else { break }
            mark = newest
            try? store.setMeta(key: Self.messagesMark, value: String(mark))
            if rows.count < Self.messagesChunk { break }
        }
        let due = lock.withLock { () -> Bool in
            guard lockedTriedAt[accountId].map({ Date().timeIntervalSince($0) >= Self.lockedRetry }) ?? true else { return false }
            lockedTriedAt[accountId] = Date()
            return true
        }
        guard due, let locked = try? store.lockedMessageIds(), !locked.isEmpty else { return }
        for start in stride(from: 0, to: locked.count, by: Self.lockedChunk) {
            let ids = Array(locked[start..<min(start + Self.lockedChunk, locked.count)])
            let rows = (try? pool.read { db in try MessageEntity.fetchAll(db, keys: ids) }) ?? []
            let opened = rows.compactMap { Self.storedMessage($0, opener: opener) }.filter { !($0["body"] is NSNull) }
            if let json = Self.messagesJson(opened) { _ = try? store.putMessages(messagesJson: json) }
        }
    }
}
