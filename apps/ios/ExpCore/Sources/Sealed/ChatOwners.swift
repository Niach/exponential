import Foundation
import GRDB

/// Which signed-in accounts' chat lists name a root (the owner of a chat key
/// kept before keys were stored with their account).
public enum ChatOwners {
    public static func read(_ db: DatabaseManager, rootIds: [String]) -> [String: [String]] {
        let wanted = Set(rootIds)
        var out: [String: [String]] = [:]
        for accountId in db.openAccountIds.sorted() {
            guard let pool = db.poolIfOpen(forAccountId: accountId) else { continue }
            let listed = (try? pool.read { try String.fetchAll($0, sql: #"SELECT "id" FROM "sessions""#) }) ?? []
            for root in Set(listed.map { $0.lowercased() }).intersection(wanted) { out[root, default: []].append(accountId) }
        }
        return out
    }
}
