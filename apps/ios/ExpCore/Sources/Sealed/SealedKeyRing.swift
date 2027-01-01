import Foundation
import os

private let logger = Logger(subsystem: "at.exponential", category: "TreeKeys")

// EXP-1459: the tree secrets this install holds, in memory (opening runs on
// every row render) over the persistent store the app plugs in (the shared
// keychain, ExpPush `TreeKeyStore`), plus the opener every view reads
// sealed content through.

/// The persistent side of the key ring (the keychain in the app).
public struct TreeKeyPersistence: Sendable {
    /// What is kept beside the keys.
    public enum Note: String, Sendable {
        /// `TreeKeyLocks`.
        case locks
        /// Root (lowercase) → the accounts its key was fetched for.
        case owners
        /// `KeptTrust`.
        case trust
        /// `OldInstalls`.
        case installs
    }

    /// Throws when the store cannot be read (never taken for empty).
    public let load: @Sendable () throws -> [String: [UInt32: Data]]
    public let save: @Sendable (_ rootId: String, _ epoch: UInt32, _ secret: Data) -> Void
    public let removeAll: @Sendable () -> Void
    /// nil = none kept; throws when it cannot be read (never taken for none).
    public let readNote: @Sendable (Note) throws -> Data?
    /// False when the store refused the write (the old note stays).
    public let writeNote: @Sendable (Note, Data) -> Bool

    public init(
        load: @escaping @Sendable () throws -> [String: [UInt32: Data]],
        save: @escaping @Sendable (String, UInt32, Data) -> Void,
        removeAll: @escaping @Sendable () -> Void,
        readNote: @escaping @Sendable (Note) throws -> Data? = { _ in nil },
        writeNote: @escaping @Sendable (Note, Data) -> Bool = { _, _ in true }
    ) {
        self.load = load
        self.save = save
        self.removeAll = removeAll
        self.readNote = readNote
        self.writeNote = writeNote
    }

    public static let memory = TreeKeyPersistence(load: { [:] }, save: { _, _, _ in }, removeAll: {})
}

extension Notification.Name {
    /// Posted (any thread) when the ring gained or dropped secrets: rows that
    /// showed the locked placeholder re-open.
    public static let sealedKeysChanged = Notification.Name("at.exponential.sealedKeysChanged")
}

public final class SealedKeyRing: @unchecked Sendable {
    /// `sealedKeysChanged` userInfo: the roots that gained a secret ([String]);
    /// absent = every root (the ring was cleared).
    public static let rootIdsKey = "rootIds"
    private let lock = NSLock()
    private let persistence: TreeKeyPersistence
    private var loaded = false
    private var keys: [String: [UInt32: Data]] = [:]
    private var locks: TreeKeyLocks?
    /// The locks before a lock that could not be saved yet.
    private var unsaved: TreeKeyLocks?
    private var owners: [String: Set<String>]?
    private var _version = 0

    public init(persistence: TreeKeyPersistence) {
        self.persistence = persistence
    }

    /// Bumps whenever the ring changes (cache key for opened content).
    public var version: Int { lock.withLock { _version } }

    private func ensureLoaded() {
        if !loaded { _ = reload() }
    }

    /// Takes in what the store holds. False = it cannot be read right now.
    private func reload() -> Bool {
        guard let stored = try? persistence.load() else { return false }
        loaded = true
        for (root, epochs) in stored { keys[root.lowercased(), default: [:]].merge(epochs) { held, _ in held } }
        return true
    }

    /// The locks; nil = they cannot be read right now: every key is locked.
    private func currentLocks() -> TreeKeyLocks? {
        if let locks { return locks }
        do {
            let data = try persistence.readNote(.locks)
            locks = try data.map { try JSONDecoder().decode(TreeKeyLocks.self, from: $0) } ?? TreeKeyLocks()
        } catch {
            logger.error("The key locks could not be read: every chat key stays locked")
        }
        return locks
    }

    private func currentOwners() -> [String: Set<String>] {
        if let owners { return owners }
        guard let data = try? persistence.readNote(.owners) else { return [:] }
        let read = (try? JSONDecoder().decode([String: Set<String>].self, from: data)) ?? [:]
        owners = read
        return read
    }

    /// The secrets that open content of `rootId` here, by epoch.
    public func keys(rootId: String) -> [UInt32: Data] {
        lock.withLock {
            ensureLoaded()
            guard let held = keys[rootId.lowercased()] else { return [:] }
            guard let locks = currentLocks() else { return [:] }
            return held.filter { !locks.isHidden(rootId: rootId, epoch: $0.key) }
        }
    }

    /// The secrets of `rootId` this install may write, call and key others
    /// with: never a locked one.
    public func usable(rootId: String) -> [UInt32: Data] {
        lock.withLock {
            ensureLoaded()
            guard let held = keys[rootId.lowercased()] else { return [:] }
            guard let locks = currentLocks() else { return [:] }
            return held.filter { !locks.isLocked(rootId: rootId, epoch: $0.key) }
        }
    }

    /// Whether the secret is kept here, locked or not.
    public func holds(rootId: String, epoch: UInt32) -> Bool {
        lock.withLock {
            ensureLoaded()
            return keys[rootId.lowercased()]?[epoch] != nil
        }
    }

    public func highestEpoch(rootId: String) -> UInt32? {
        lock.withLock {
            ensureLoaded()
            return keys[rootId.lowercased()]?.keys.max()
        }
    }

    public func isLocked(rootId: String, epoch: UInt32) -> Bool {
        lock.withLock { currentLocks()?.isLocked(rootId: rootId, epoch: epoch) ?? true }
    }

    /// Whether this install ever lost its place, with keys or without: it answers no other device from
    /// its stored chats then (which chat a text belongs to is the server's word).
    public var hasLocks: Bool {
        lock.withLock { currentLocks()?.lost ?? true }
    }

    /// Whether a key of `rootId` waits for its accounts' approval: the chat's
    /// stored text is not shown or found here either then.
    public func waits(rootId: String) -> Bool {
        lock.withLock {
            ensureLoaded()
            guard let held = keys[rootId.lowercased()], !held.isEmpty else { return false }
            guard let locks = currentLocks() else { return true }
            return held.keys.contains { locks.isHidden(rootId: rootId, epoch: $0) }
        }
    }

    /// Adds secrets; persists and notifies only what is new. A locked key
    /// stays locked when it is handed over again. `late` = the install's own
    /// key changed since these were made: they are kept locked.
    public func add(_ entries: [(rootId: String, epoch: UInt32, secret: Data)], accountId: String? = nil, late: Bool = false) {
        if late, !lockLate(entries.map { ($0.rootId, $0.epoch) }, accountId: accountId) { return }
        let (fresh, noted): ([(String, UInt32, Data)], Data?) = lock.withLock {
            ensureLoaded()
            var out: [(String, UInt32, Data)] = []
            var owned = currentOwners()
            let before = owned
            for entry in entries where entry.secret.count == 32 {
                let root = entry.rootId.lowercased()
                if let accountId { owned[root, default: []].insert(accountId) }
                if keys[root]?[entry.epoch] == entry.secret { continue }
                keys[root, default: [:]][entry.epoch] = entry.secret
                out.append((root, entry.epoch, entry.secret))
            }
            if !out.isEmpty { _version += 1 }
            guard owned != before else { return (out, nil) }
            owners = owned
            return (out, try? JSONEncoder().encode(owned))
        }
        if let noted { _ = persistence.writeNote(.owners, noted) }
        guard !fresh.isEmpty else { return }
        for (root, epoch, secret) in fresh { persistence.save(root, epoch, secret) }
        NotificationCenter.default.post(
            name: .sealedKeysChanged,
            object: self,
            userInfo: [SealedKeyRing.rootIdsKey: Array(Set(fresh.map(\.0)))]
        )
    }

    /// Locks every secret held now (`TreeKeyLocks`), in memory first. False =
    /// the lock could not be saved: the caller changes nothing else and tries
    /// again. `accountsOf` = the accounts whose chat lists name a root, for
    /// the keys kept without one. `removed` = the accounts that removed this
    /// install; `trustOf` = a signed-in account's pin store, kept (`KeptTrust`)
    /// for the others. `lost` = this install had another identity before.
    public func lockAll(
        removed: Set<String> = [],
        lost: Bool = false,
        trustOf: (_ accountId: String) -> TrustStore? = { _ in nil },
        accountsOf: (_ rootIds: [String]) -> [String: [String]]
    ) -> Bool {
        // From the store itself: a key that cannot be read now would escape the lock.
        guard let roots = lock.withLock({ reload() ? keys.keys.sorted() : nil }) else {
            logger.error("The chat keys could not be read: nothing is locked yet")
            return false
        }
        let listed = accountsOf(roots)
        let saved = lock.withLock { () -> Bool in
            guard let current = currentLocks() else { return false }
            let before = unsaved ?? current
            var next = before
            let owned = currentOwners()
            let fresh = next.lock(keys.flatMap { root, epochs in epochs.keys.map { (root, $0) } }) { root in
                owned[root].map(Array.init) ?? listed[root] ?? []
            }
            if lost || !removed.isEmpty || !fresh.isEmpty { next.lostItsPlace() }
            for accountId in removed { next.keepForGood(accountId) }
            next.mayLiftLater(keepTrust(fresh, removed: removed, trustOf: trustOf))
            locks = next
            _version += 1
            guard let data = try? JSONEncoder().encode(next), persistence.writeNote(.locks, data) else {
                unsaved = before
                return false
            }
            unsaved = nil
            return true
        }
        NotificationCenter.default.post(name: .sealedKeysChanged, object: self, userInfo: [SealedKeyRing.rootIdsKey: roots])
        return saved
    }

    private func lockLate(_ names: [(rootId: String, epoch: UInt32)], accountId: String?) -> Bool {
        lock.withLock {
            guard var next = currentLocks() else { return false }
            let open = next.open
            _ = next.lock(names) { _ in accountId.map { [$0] } ?? [] }
            next.reopen(open)
            guard let data = try? JSONEncoder().encode(next), persistence.writeNote(.locks, data) else { return false }
            locks = next
            return true
        }
    }

    /// Keeps the pin stores of the accounts that did not remove this install.
    /// Returns the names whose every account has one kept; none when that
    /// could not be read or saved (those locks stay for good).
    private func keepTrust(_ fresh: [String: [String]], removed: Set<String>, trustOf: (String) -> TrustStore?) -> [String] {
        var kept: Set<String> = []
        let saved = changeTrust { trust in
            for accountId in removed { trust.forget(accountId) }
            for accountId in Set(fresh.values.joined()).subtracting(removed) where accountId != TreeKeyLocks.unknownOwner {
                let names = fresh.filter { $0.value.contains(accountId) }.map(\.key)
                if trust.keep(accountId, store: trustOf(accountId), keys: names) { kept.insert(accountId) }
            }
        }
        return saved ? fresh.filter { kept.isSuperset(of: $0.value) }.map(\.key) : []
    }

    /// False when the kept trust could not be read (it is never overwritten
    /// then) or saved. Called under `lock`.
    private func changeTrust(_ change: (inout KeptTrust) -> Void) -> Bool {
        do {
            let before = try persistence.readNote(.trust).map { try JSONDecoder().decode(KeptTrust.self, from: $0) } ?? KeptTrust()
            var next = before
            change(&next)
            return try next == before || persistence.writeNote(.trust, JSONEncoder().encode(next))
        } catch {
            logger.error("The trust kept for the key locks could not be read")
            return false
        }
    }

    /// The old key's approval of the new one, kept for a later version.
    public func keepApprovals(_ sign: (TrustStore) -> KeptTrust.Approval?) {
        lock.withLock { _ = changeTrust { $0.add(sign) } }
    }

    /// The person signed `accountId` out here while others stay: what was
    /// kept to lift its locks goes.
    public func signedOut(accountId: String) {
        lock.withLock {
            _ = changeTrust { $0.forget(accountId) }
            guard var next = currentLocks() else { return }
            next.keepForGood(accountId)
            guard next != locks, let data = try? JSONEncoder().encode(next) else { return }
            locks = next
            _ = persistence.writeNote(.locks, data)
        }
    }

    /// `accountId` is approved on this install: its locked chats open here again.
    public func approve(accountId: String, signedIn: Set<String>) {
        let roots = lock.withLock { () -> [String]? in
            guard var next = currentLocks(), !next.keys.isEmpty else { return nil }
            let before = next
            next.approve(accountId, signedIn: signedIn)
            guard next != before, let data = try? JSONEncoder().encode(next) else { return nil }
            locks = next
            _version += 1
            _ = persistence.writeNote(.locks, data)
            ensureLoaded()
            return Array(keys.keys)
        }
        guard let roots else { return }
        NotificationCenter.default.post(name: .sealedKeysChanged, object: self, userInfo: [SealedKeyRing.rootIdsKey: roots])
    }

    /// Forgets every secret: the person signed the last account out here.
    /// Nothing a server answers ever leads here.
    public func removeAll() {
        lock.withLock {
            loaded = true
            keys = [:]
            locks = TreeKeyLocks()
            unsaved = nil
            owners = [:]
            _version += 1
        }
        persistence.removeAll()
        NotificationCenter.default.post(name: .sealedKeysChanged, object: self)
    }
}

/// Opens sealed bodies, cards and titles for display, memoized (an envelope
/// opens once per key-ring version). A row this install holds no key for
/// asks the holder for it (`onMissingKey`, throttled there) and shows the
/// locked placeholder until the wrap lands.
public final class SealedOpener: @unchecked Sendable {
    /// The app's opener (set once at launch by AppDependencies); the default
    /// opens plaintext only.
    nonisolated(unsafe) public static var shared = SealedOpener(
        crypto: UnavailableSealedCrypto(),
        ring: SealedKeyRing(persistence: .memory)
    )

    public let crypto: SealedCrypto
    public let ring: SealedKeyRing
    private let lock = NSLock()
    private var bodies: [String: OpenedText] = [:]
    private var cards: [String: OpenedCardJson] = [:]
    private var cacheVersion = -1
    private var missing: (@Sendable (String) -> Void)?

    public init(crypto: SealedCrypto, ring: SealedKeyRing) {
        self.crypto = crypto
        self.ring = ring
    }

    /// Called with a root id whose content this install can't open yet.
    public func onMissingKey(_ handler: @escaping @Sendable (String) -> Void) {
        lock.withLock { missing = handler }
    }

    private func cacheReset() {
        let version = ring.version
        if version != cacheVersion || bodies.count + cards.count > 4000 {
            bodies.removeAll(keepingCapacity: true)
            cards.removeAll(keepingCapacity: true)
            cacheVersion = version
        }
    }

    private func report(_ status: SealStatus, rootId: String?) {
        guard status == .noKey, let rootId, let handler = lock.withLock({ missing }) else { return }
        handler(rootId)
    }

    /// A body / sealed title / digest preview. Plaintext passes untouched.
    public func body(_ body: String, rootId: String?) -> OpenedText {
        guard SealedEnvelope.isSealedBody(body) else { return .plain(body) }
        let key = "\(rootId ?? "")|\(body)"
        if let hit = lock.withLock({ () -> OpenedText? in
            cacheReset()
            return bodies[key]
        }) { return hit }
        let opened = crypto.openBody(body, keys: rootId.map { ring.keys(rootId: $0) } ?? [:])
        lock.withLock { bodies[key] = opened }
        report(opened.status, rootId: rootId)
        return opened
    }

    /// The readable text of a body, or nil when it is locked.
    public func text(_ body: String?, rootId: String?) -> String? {
        guard let body else { return nil }
        return self.body(body, rootId: rootId).text
    }

    /// A `messages.card` JSON: the full card, or the clear part when locked.
    public func card(_ json: String, rootId: String?) -> OpenedCardJson {
        guard SealedEnvelope.mayBeSealedCard(json) else { return OpenedCardJson(status: .plain, epoch: nil, json: json) }
        let key = "\(rootId ?? "")|\(json)"
        if let hit = lock.withLock({ () -> OpenedCardJson? in
            cacheReset()
            return cards[key]
        }) { return hit }
        let opened = crypto.openCard(json, keys: rootId.map { ring.keys(rootId: $0) } ?? [:])
        lock.withLock { cards[key] = opened }
        report(opened.status, rootId: rootId)
        return opened
    }

    /// A session's display title: the opened `sealed_title`, else the clear
    /// `title` (a neutral fallback once titles are sealed).
    public func title(sealedTitle: String?, title: String?, rootId: String?) -> String? {
        if let sealedTitle, let text = body(sealedTitle, rootId: rootId).text, !text.isEmpty { return text }
        return title
    }
}

/// One message's content as the views read it (EXP-1459).
public struct SealedMessage {
    public let body: String
    public let status: SealStatus

    /// A row's body + card JSON TEXT: the opened body ("" when locked), the
    /// opened card JSON (or its clear part) and the worse of the two statuses.
    public static func open(body: String, card: String?, rootId: String?, opener: SealedOpener = .shared) -> (body: String, card: String?, status: SealStatus) {
        let text = opener.body(body, rootId: rootId)
        let opened = card.map { opener.card($0, rootId: rootId) }
        return (text.text ?? "", opened?.json ?? card, worse(text.status, opened?.status))
    }

    /// The text a bubble draws for a body (#EXP-1954): the opened text, or
    /// the locked placeholder copy, never the envelope.
    public static func shownBody(_ body: String, rootId: String?, opener: SealedOpener = .shared) -> String {
        let opened = opener.body(body, rootId: rootId)
        return SealedPlaceholder.reason(opened.status).map(SealedPlaceholder.copy) ?? opened.text ?? ""
    }

    /// A digest entry (its card is already an object).
    public static func open(body: String, card: [String: Any]?, rootId: String?, opener: SealedOpener = .shared) -> (body: String, card: [String: Any]?, status: SealStatus) {
        guard let card, card["sealed"] != nil,
              let data = try? JSONSerialization.data(withJSONObject: card, options: [.sortedKeys]),
              let json = String(data: data, encoding: .utf8) else {
            let text = opener.body(body, rootId: rootId)
            return (text.text ?? "", card, text.status)
        }
        let opened = open(body: body, card: json, rootId: rootId, opener: opener)
        let object = opened.card.flatMap { (try? JSONSerialization.jsonObject(with: Data($0.utf8))) as? [String: Any] }
        return (opened.body, object, opened.status)
    }

    /// An escalated `ask` mirror's `card.sealedCard` (contract addendum
    /// 2026-10-30: the origin card sealed to the mirror's tree), opened with
    /// that tree's key; nil = not a mirror carrying one, or not readable.
    public static func escalatedCard(_ card: String?, rootId: String?, opener: SealedOpener = .shared) -> String? {
        guard let card, card.contains("\"sealedCard\""),
              let object = (try? JSONSerialization.jsonObject(with: Data(card.utf8))) as? [String: Any],
              object["kind"] as? String == "ask",
              let sealed = object["sealedCard"] as? [String: Any], sealed["sealed"] != nil,
              let data = try? JSONSerialization.data(withJSONObject: sealed, options: [.sortedKeys]),
              let json = String(data: data, encoding: .utf8) else { return nil }
        let opened = opener.card(json, rootId: rootId)
        return opened.status == .opened ? opened.json : nil
    }

    static func worse(_ a: SealStatus, _ b: SealStatus?) -> SealStatus {
        guard let b else { return a }
        return a.isReadable ? b : a
    }
}
