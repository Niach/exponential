import Foundation

/// #EXP-2782 (owner 2026-12-15: 'we dont want any account switchers anywhere.
/// NO ACTIVE TEAM.'): every signed-in server shows together. A list that
/// reads each server's store on its own folds the servers' rows here, each
/// row keeping the account it opens in. The home account (the one the
/// sign-in flow last used) comes first wherever two rows tie.
public enum AllAccounts {
    /// One row and the account it lives in.
    public struct Tagged<Value> {
        public let accountId: String
        public let value: Value

        public init(accountId: String, value: Value) {
            self.accountId = accountId
            self.value = value
        }
    }

    /// The signed-in account ids, the home account first, then the stored order.
    public static func homeFirst(_ accountIds: [String], home: String?) -> [String] {
        guard let home, accountIds.contains(home) else { return accountIds }
        return [home] + accountIds.filter { $0 != home }
    }

    /// Lists already in their own order (a ranked search, a capped menu):
    /// one row from each server in turn, so each server's best rows lead; a
    /// repeated id is kept once (the earlier server's); `limit` caps the result.
    public static func interleave<T>(
        _ lists: [Tagged<[T]>], limit: Int? = nil, id: (T) -> String
    ) -> [Tagged<T>] {
        var out: [Tagged<T>] = []
        var seen = Set<String>()
        let longest = lists.map(\.value.count).max() ?? 0
        for index in 0 ..< longest {
            for list in lists where index < list.value.count {
                if let limit, out.count >= limit { return out }
                let row = list.value[index]
                guard seen.insert(id(row)).inserted else { continue }
                out.append(Tagged(accountId: list.accountId, value: row))
            }
        }
        return out
    }

    /// THE Needs you rows of every server in one list, needs-you.json's own
    /// order (newest first, the message id breaking a tie).
    public static func needsYou(_ lists: [Tagged<[NeedsYou.Row]>]) -> [Tagged<NeedsYou.Row>] {
        let rows = lists.flatMap { list in list.value.map { Tagged(accountId: list.accountId, value: $0) } }
        var seen = Set<String>()
        return rows
            .sorted { a, b in
                let at = SessionTree.ms(a.value.createdAt) ?? 0, bt = SessionTree.ms(b.value.createdAt) ?? 0
                return at != bt ? at > bt : a.value.messageId > b.value.messageId
            }
            .filter { seen.insert($0.value.messageId).inserted }
    }

    /// The New composer's team filter over every server's teams (`teams`:
    /// each team's account). A pick in the composer's own account is
    /// `NewComposer.teamFilterPick` over that account's teams; a team of
    /// another server moves the composer there, on just that team (one
    /// send, one server). All teams = the composer's own account's.
    public static func teamFilterPick(
        _ current: NewComposer.TeamFilter, pick: String, teams: [Tagged<String>], accountId: String
    ) -> (accountId: String, filter: NewComposer.TeamFilter) {
        if pick != NewComposer.allTeamsValue, let other = teams.first(where: { $0.value == pick }),
           other.accountId != accountId {
            return (other.accountId, .teams([pick]))
        }
        let own = teams.filter { $0.accountId == accountId }.map(\.value)
        return (accountId, NewComposer.teamFilterPick(current, pick: pick, teamIds: own))
    }

    /// The app icon's long-press menu over every server: the statics once,
    /// then each server's chat entries in turn, capped at `maxEntries`.
    public static func appShortcuts(_ lists: [[AppShortcuts.Entry]]) -> [AppShortcuts.Entry] {
        let fixed = AppShortcuts.statics.compactMap { id in lists.lazy.compactMap { $0.first { $0.id == id } }.first }
        let rest = lists.enumerated().map { index, entries in
            Tagged(accountId: String(index), value: entries.filter { !AppShortcuts.statics.contains($0.id) })
        }
        let room = max(0, AppShortcuts.maxEntries - fixed.count)
        return fixed + interleave(rest, limit: room, id: \.id).map(\.value)
    }
}

extension AllAccounts.Tagged: Sendable where Value: Sendable {}
extension AllAccounts.Tagged: Equatable where Value: Equatable {}
