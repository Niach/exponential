import Foundation

/// #EXP-2263 (scope-picker.json `storage`): THE ScopePicker's recent picks,
/// per account per surface (`chat` | `issue` | `share`), in the app-group
/// defaults so the share extension reads and writes the same lists. A
/// SUCCESSFUL create records its destination (`ScopePicker.recordUse`).
public enum ScopeRecents {
    public enum Surface: String, CaseIterable, Sendable {
        case chat, issue, share
    }

    private struct Stored: Codable {
        let teamId: String
        let boardId: String?
    }

    public static func read(
        accountId: String, surface: Surface, defaults: UserDefaults? = SharedAppGroup.defaults
    ) -> [ScopePicker.Entry] {
        guard !accountId.isEmpty, let defaults,
              let data = defaults.data(forKey: ScopePicker.recentKey(account: accountId, surface: surface.rawValue)),
              let list = try? JSONDecoder().decode([Stored].self, from: data)
        else { return [] }
        return list.map { ScopePicker.Entry(teamId: $0.teamId, boardId: $0.boardId) }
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
