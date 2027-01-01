import Foundation
import os

private let logger = Logger(subsystem: "at.exponential", category: "InstallNode")

/// The installs this phone had under an earlier identity, on the accounts that
/// did not remove it. Each is signed off only once the phone is approved there
/// with its new identity: an approved device is always left, and the chats
/// then get a key that is not locked here.
public struct OldInstalls: Sendable {
    struct Kept: Codable, Equatable {
        /// Account → this identity's install there.
        var current: [String: String] = [:]
        /// Account → the earlier ones, still to be signed off.
        var old: [String: [String]] = [:]
    }

    private let read: @Sendable () throws -> Data?
    private let write: @Sendable (Data) -> Bool

    public init(read: @escaping @Sendable () throws -> Data?, write: @escaping @Sendable (Data) -> Bool) {
        self.read = read
        self.write = write
    }

    /// In memory (tests, previews).
    public static func memory() -> OldInstalls {
        let box = Box()
        return OldInstalls(read: { box.lock.withLock { box.data } }, write: { data in box.lock.withLock { box.data = data }; return true })
    }

    private final class Box: @unchecked Sendable {
        let lock = NSLock()
        var data: Data?
    }

    /// False when it could not be read or saved.
    private func change(_ body: (inout Kept) -> Void) -> Bool {
        do {
            // One that does not decode is given up: old devices stay listed.
            let before = try read().flatMap { try? JSONDecoder().decode(Kept.self, from: $0) } ?? Kept()
            var next = before
            body(&next)
            return try next == before || write(JSONEncoder().encode(next))
        } catch {
            logger.error("The old installs could not be read")
            return false
        }
    }

    func registered(accountId: String, installId: String) {
        _ = change {
            $0.current[accountId] = installId
            // The identity did not change after all: this one is in use.
            $0.old[accountId]?.removeAll { $0 == installId }
        }
    }

    /// Before the identity changes. `removed` = the accounts that removed this phone.
    func retire(removed: Set<String>) -> Bool {
        change {
            for accountId in removed { $0.current[accountId] = nil }
            for (accountId, installId) in $0.current where $0.old[accountId]?.contains(installId) != true {
                $0.old[accountId, default: []].append(installId)
            }
            $0.current = [:]
        }
    }

    /// Whether this phone is registered anywhere under the identity it had.
    /// A note that is there but can't be read counts as yes.
    var holdsInstalls: Bool {
        do {
            guard let data = try read() else { return false }
            return try !JSONDecoder().decode(Kept.self, from: data).current.isEmpty
        } catch {
            return true
        }
    }

    func waiting(accountId: String) -> [String] {
        guard let data = try? read(), let kept = try? JSONDecoder().decode(Kept.self, from: data) else { return [] }
        return kept.old[accountId] ?? []
    }

    func signedOff(accountId: String, installId: String) {
        _ = change { $0.old[accountId]?.removeAll { $0 == installId } }
    }

    func forget(accountId: String) {
        _ = change {
            $0.current[accountId] = nil
            $0.old[accountId] = nil
        }
    }
}
