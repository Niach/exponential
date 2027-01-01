import Foundation

/// The chat keys this install keeps but no longer passes on: every key held
/// when the install's own key changed after the server removed it. This
/// version lifts no lock. A locked key opens its chat here only once every
/// account the chat belongs to is approved on this install again; it is never
/// wrapped for another install, rotated with, sealed to or used in a call.
/// The Notification Service Extension reads the same item (ExpPush
/// `TreeKeyStore.keys`), so the JSON is shared.
public struct TreeKeyLocks: Codable, Equatable, Sendable {
    /// The owner of a key whose account is not known: it opens once every
    /// signed-in account is approved.
    public static let unknownOwner = ""

    /// `root:epoch` (root lowercase) → the accounts the chat belongs to.
    public private(set) var keys: [String: [String]] = [:]
    /// The accounts approved here again since the last lock.
    public private(set) var open: Set<String> = []
    /// The locks a later version may lift: no account of the chat had removed
    /// this install (`KeptTrust`). Every other one stays for good.
    public private(set) var later: Set<String> = []

    /// A server removed this install, or its identity was lost: also when it
    /// held no key then. It hands no stored text to another device any more.
    public private(set) var lost = false

    public init() {}

    static func name(_ rootId: String, _ epoch: UInt32) -> String { "\(rootId.lowercased()):\(epoch)" }

    public func isLocked(rootId: String, epoch: UInt32) -> Bool { keys[Self.name(rootId, epoch)] != nil }

    /// Locked, and its account is not approved here again yet.
    public func isHidden(rootId: String, epoch: UInt32) -> Bool {
        guard let owners = keys[Self.name(rootId, epoch)] else { return false }
        return owners.isEmpty || !owners.allSatisfy(open.contains)
    }

    /// Locks `held`; what was open before closes again. Returns the names
    /// locked now and their accounts.
    mutating func lock(_ held: [(rootId: String, epoch: UInt32)], owners: (String) -> [String]) -> [String: [String]] {
        var fresh: [String: [String]] = [:]
        for key in held where !isLocked(rootId: key.rootId, epoch: key.epoch) {
            let found = owners(key.rootId.lowercased())
            let name = Self.name(key.rootId, key.epoch)
            keys[name] = found.isEmpty ? [Self.unknownOwner] : found.sorted()
            fresh[name] = keys[name]
        }
        open = []
        return fresh
    }

    mutating func reopen(_ accounts: Set<String>) { open = accounts }

    mutating func lostItsPlace() { lost = true }

    mutating func mayLiftLater(_ names: some Sequence<String>) { later.formUnion(names) }

    /// The account removed this install or was signed out: its locks stay for good.
    mutating func keepForGood(_ accountId: String) {
        later = later.filter { keys[$0]?.contains(accountId) != true }
    }

    /// `accountId` is approved here; `signedIn` = every signed-in account.
    mutating func approve(_ accountId: String, signedIn: Set<String>) {
        open.insert(accountId)
        if !signedIn.isEmpty, signedIn.isSubset(of: open) { open.insert(Self.unknownOwner) }
    }
}
