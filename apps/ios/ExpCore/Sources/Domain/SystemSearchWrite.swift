import Foundation

/// #PERF-39: one account's Spotlight pass, OFF the main actor (a 1200-item
/// pass built its `CSSearchableItem`s on the main thread and hung the app
/// 3–4 s). The pass runs DETACHED (never on the caller's actor) and talks to
/// the index in bounded batches through `Sink` (the app's CoreSpotlight
/// calls; the tests' recorder). Same pass as before: the ids that left are
/// deleted (the first pass of a process deletes the whole domain), then the
/// current items are upserted.
extension SystemSearch {
    /// Items (and deleted ids) per index call.
    public static let writeBatch = 100

    public struct Sink: Sendable {
        public let deleteDomain: @Sendable (_ domain: String) async throws -> Void
        public let deleteIdentifiers: @Sendable (_ uniqueIdentifiers: [String]) async throws -> Void
        /// Builds and indexes one batch (`domain`, then the items).
        public let index: @Sendable (_ domain: String, _ items: [Item]) async throws -> Void

        public init(
            deleteDomain: @escaping @Sendable (String) async throws -> Void,
            deleteIdentifiers: @escaping @Sendable ([String]) async throws -> Void,
            index: @escaping @Sendable (String, [Item]) async throws -> Void
        ) {
            self.deleteDomain = deleteDomain
            self.deleteIdentifiers = deleteIdentifiers
            self.index = index
        }
    }

    /// A Spotlight item's unique id: the domain, then the item id (unique
    /// across accounts holding the same issue).
    public static func uniqueIdentifier(accountId: String, itemId: String) -> String {
        "\(domain(accountId: accountId))/\(itemId)"
    }

    /// Writes one pass and returns the item ids the domain now holds; nil when
    /// the caller was cancelled before the pass finished (signed out: its
    /// domain is deleted elsewhere). `previous` nil = the first pass in this
    /// process (whatever an earlier run left goes).
    public static func write(
        accountId: String,
        items: [Item],
        previous: Set<String>?,
        batch: Int = writeBatch,
        sink: Sink
    ) async throws -> Set<String>? {
        let pass = Task.detached(priority: .utility) { () async throws -> Set<String>? in
            let domain = domain(accountId: accountId)
            let next = Set(items.map(\.id))
            if let previous {
                let left = previous.subtracting(next).sorted()
                    .map { uniqueIdentifier(accountId: accountId, itemId: $0) }
                for start in stride(from: 0, to: left.count, by: batch) {
                    try await sink.deleteIdentifiers(Array(left[start..<min(start + batch, left.count)]))
                }
            } else {
                try await sink.deleteDomain(domain)
            }
            // Cancelled meanwhile: stop between batches.
            for start in stride(from: 0, to: items.count, by: batch) {
                guard !Task.isCancelled else { return nil }
                try await sink.index(domain, Array(items[start..<min(start + batch, items.count)]))
            }
            return Task.isCancelled ? nil : next
        }
        return try await withTaskCancellationHandler {
            try await pass.value
        } onCancel: {
            pass.cancel()
        }
    }
}
