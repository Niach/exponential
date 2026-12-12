import Foundation

/// #PERF-9 STORED TAILS, GONE since #EDE-114: the chat store (`ChatStoreHub`)
/// replaced them, and every build at the iOS floor (0.14.153) already read
/// them in (#EXP-2709). Files an older build left behind,
/// `<directory>/<account>/<sessionId>.tail`, are only deleted on sign-out.
public final class SteerStoredTailStore: @unchecked Sendable {
    public static let shared = SteerStoredTailStore(directory: defaultDirectory)

    public static var defaultDirectory: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("Exponential/feed-tails", isDirectory: true)
    }

    private let directory: URL
    private let queue = DispatchQueue(label: "at.exponential.stored-tail", qos: .utility)

    public init(directory: URL) {
        self.directory = directory
    }

    /// Sign-out: every tail of these accounts goes.
    public func removeAccounts(_ accountIds: Set<String>) {
        guard !accountIds.isEmpty else { return }
        let folders = accountIds.map(folder(accountId:))
        queue.async {
            for folder in folders { try? FileManager.default.removeItem(at: folder) }
        }
    }

    /// Waits for the deletes already queued (tests).
    func drain() {
        queue.sync {}
    }

    func folder(accountId: String) -> URL {
        directory.appendingPathComponent(Self.safe(accountId), isDirectory: true)
    }

    private static func safe(_ name: String) -> String {
        String(name.map { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "." || $0 == "_" ? $0 : "_" })
    }
}
