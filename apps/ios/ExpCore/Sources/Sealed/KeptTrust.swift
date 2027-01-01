import Foundation

/// What an account trusted before this install's own key changed without the
/// account having removed it. Kept for a later version, which may lift the
/// locks of that account's chat keys with it. Nothing reads it yet.
public struct KeptTrust: Codable, Equatable, Sendable {
    /// The old key's ordinary `approve` for the key that followed it. Never sent.
    public struct Approval: Codable, Equatable, Sendable {
        public let approverEndpointId: String
        public let subjectEndpointId: String
        public let x25519Public: String
        public let signature: String
    }

    public struct Entry: Codable, Equatable, Sendable {
        /// The account's pin store as it was (`TrustStore`).
        public let store: TrustStore
        /// The keys locked at that change (`TreeKeyLocks` names).
        public internal(set) var keys: [String]
        public internal(set) var approvals: [Approval] = []
    }

    /// By account id, the oldest first.
    public private(set) var accounts: [String: [Entry]] = [:]

    public init() {}

    /// Keeps `store` with the keys locked now. While the account has not
    /// approved this install again, its older entry stays the last one.
    mutating func keep(_ accountId: String, store: TrustStore?, keys: [String]) -> Bool {
        var entries = accounts[accountId] ?? []
        if let last = entries.last, store?.joined != true || store == last.store {
            entries[entries.count - 1].keys = Set(last.keys).union(keys).sorted()
        } else if let store {
            entries.append(Entry(store: store, keys: keys.sorted()))
        } else {
            return false
        }
        accounts[accountId] = entries
        return true
    }

    mutating func forget(_ accountId: String) { accounts[accountId] = nil }

    /// Adds the old key's approval of the new one to every account's last entry.
    mutating func add(_ sign: (TrustStore) -> Approval?) {
        for (accountId, entries) in accounts {
            guard let last = entries.last, let approval = sign(last.store) else { continue }
            accounts[accountId]![entries.count - 1].approvals.append(approval)
        }
    }

    /// `old`'s approval of `new`, for the account `store` belongs to.
    public static func approval(old: Data, new: Data, store: TrustStore, trust: TrustCrypto, sealed: SealedCrypto) -> Approval? {
        guard !store.userId.isEmpty,
              let approver = try? trust.endpointId(identity: old),
              let subject = try? trust.endpointId(identity: new),
              let x25519 = try? sealed.installKey(identity: new).publicKey else { return nil }
        guard let message = InstallApproval.message(.approve, userId: store.userId, endpointId: subject, x25519Public: x25519),
              let signature = try? trust.sign(identity: old, message: message) else { return nil }
        return Approval(approverEndpointId: approver, subjectEndpointId: subject, x25519Public: x25519, signature: signature)
    }
}
