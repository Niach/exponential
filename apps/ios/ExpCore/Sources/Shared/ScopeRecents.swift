import Foundation

/// #EXP-2263 (scope-picker.json `storage`): THE ScopePicker's recent picks,
/// per account per surface (`chat` | `issue` | `share`), in the app-group
/// defaults so the share extension reads and writes the same lists. A
/// SUCCESSFUL create records its destination (`ScopePicker.recordUse`).
/// The account-less legacy `picker_last_used_board_v1` seeds the `issue`
/// recents of the account that first reads them, then is deleted.
public enum ScopeRecents {
    public enum Surface: String, CaseIterable, Sendable {
        case chat, issue, share
    }

    private struct Stored: Codable {
        let teamId: String
        let boardId: String?
    }

    /// The legacy value's shape (`SharedBoardMirror.LastUsedBoard`).
    private struct Legacy: Codable {
        let accountId: String
        let boardId: String
    }

    public static func read(
        accountId: String, surface: Surface, defaults: UserDefaults? = SharedAppGroup.defaults,
        teamOfBoard: (String) -> String? = { _ in nil }
    ) -> [ScopePicker.Entry] {
        guard !accountId.isEmpty, let defaults else { return [] }
        let key = ScopePicker.recentKey(account: accountId, surface: surface.rawValue)
        if let data = defaults.data(forKey: key), let list = try? JSONDecoder().decode([Stored].self, from: data) {
            return list.map { ScopePicker.Entry(teamId: $0.teamId, boardId: $0.boardId) }
        }
        // The new key is absent: the legacy value seeds `issue` once.
        guard surface == .issue, let data = defaults.data(forKey: ScopePicker.legacyKey) else { return [] }
        guard let legacy = try? JSONDecoder().decode(Legacy.self, from: data), legacy.accountId == accountId else {
            // Another account's (or unreadable): it seeds nobody.
            defaults.removeObject(forKey: ScopePicker.legacyKey)
            return []
        }
        // A reader that cannot place the board leaves it for one that can.
        guard let teamId = teamOfBoard(legacy.boardId) else { return [] }
        defaults.removeObject(forKey: ScopePicker.legacyKey)
        let seeded = [ScopePicker.Entry(teamId: teamId, boardId: legacy.boardId)]
        write(seeded, accountId: accountId, surface: surface, defaults: defaults)
        return seeded
    }

    /// A successful create: `entry` leads the surface's recents.
    @discardableResult
    public static func record(
        _ entry: ScopePicker.Entry, accountId: String, surface: Surface,
        defaults: UserDefaults? = SharedAppGroup.defaults
    ) -> [ScopePicker.Entry] {
        let next = ScopePicker.recordUse(read(accountId: accountId, surface: surface, defaults: defaults), entry)
        write(next, accountId: accountId, surface: surface, defaults: defaults)
        return next
    }

    /// Sign-out / remove-server: the account's lists go.
    public static func remove(accountId: String, defaults: UserDefaults? = SharedAppGroup.defaults) {
        guard !accountId.isEmpty, let defaults else { return }
        for surface in Surface.allCases {
            defaults.removeObject(forKey: ScopePicker.recentKey(account: accountId, surface: surface.rawValue))
        }
    }

    private static func write(
        _ entries: [ScopePicker.Entry], accountId: String, surface: Surface, defaults: UserDefaults?
    ) {
        guard !accountId.isEmpty, let defaults,
              let data = try? JSONEncoder().encode(entries.map { Stored(teamId: $0.teamId, boardId: $0.boardId) })
        else { return }
        defaults.set(data, forKey: ScopePicker.recentKey(account: accountId, surface: surface.rawValue))
    }
}
