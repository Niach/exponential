import Foundation

// EXP-1459: the tree secrets this install holds, in memory (opening runs on
// every row render) over the persistent store the app plugs in (the shared
// keychain, ExpPush `TreeKeyStore`), plus the opener every view reads
// sealed content through.

/// The persistent side of the key ring (the keychain in the app).
public struct TreeKeyPersistence: Sendable {
    public let load: @Sendable () -> [String: [UInt32: Data]]
    public let save: @Sendable (_ rootId: String, _ epoch: UInt32, _ secret: Data) -> Void
    public let removeAll: @Sendable () -> Void

    public init(
        load: @escaping @Sendable () -> [String: [UInt32: Data]],
        save: @escaping @Sendable (String, UInt32, Data) -> Void,
        removeAll: @escaping @Sendable () -> Void
    ) {
        self.load = load
        self.save = save
        self.removeAll = removeAll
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
    private var _version = 0

    public init(persistence: TreeKeyPersistence) {
        self.persistence = persistence
    }

    /// Bumps whenever the ring changes (cache key for opened content).
    public var version: Int { lock.withLock { _version } }

    private func ensureLoaded() {
        guard !loaded else { return }
        loaded = true
        for (root, epochs) in persistence.load() { keys[root.lowercased()] = epochs }
    }

    public func keys(rootId: String) -> [UInt32: Data] {
        lock.withLock {
            ensureLoaded()
            return keys[rootId.lowercased()] ?? [:]
        }
    }

    public func holds(rootId: String, epoch: UInt32) -> Bool {
        keys(rootId: rootId)[epoch] != nil
    }

    /// Adds secrets; persists and notifies only what is new.
    public func add(_ entries: [(rootId: String, epoch: UInt32, secret: Data)]) {
        let fresh: [(String, UInt32, Data)] = lock.withLock {
            ensureLoaded()
            var out: [(String, UInt32, Data)] = []
            for entry in entries where entry.secret.count == 32 {
                let root = entry.rootId.lowercased()
                if keys[root]?[entry.epoch] == entry.secret { continue }
                keys[root, default: [:]][entry.epoch] = entry.secret
                out.append((root, entry.epoch, entry.secret))
            }
            if !out.isEmpty { _version += 1 }
            return out
        }
        guard !fresh.isEmpty else { return }
        for (root, epoch, secret) in fresh { persistence.save(root, epoch, secret) }
        NotificationCenter.default.post(
            name: .sealedKeysChanged,
            object: self,
            userInfo: [SealedKeyRing.rootIdsKey: Array(Set(fresh.map(\.0)))]
        )
    }

    /// Forgets every secret (the install identity rotated: the wraps were
    /// for the old key).
    public func removeAll() {
        lock.withLock {
            loaded = true
            keys = [:]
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
    /// #EXP-2969: contents with files, as the views read them, per row.
    private var fileBodies: [RowKey: OpenedBody] = [:]
    private var fileCards: [RowKey: OpenedBody] = [:]
    private struct RowKey: Hashable {
        let row: SealedRow
        let content: String
    }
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
        if version != cacheVersion || bodies.count + cards.count + fileBodies.count + fileCards.count > 4000 {
            fileBodies.removeAll(keepingCapacity: true)
            fileCards.removeAll(keepingCapacity: true)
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

    /// #EXP-2969: an opened content with its files named in it. `content` =
    /// the text or the card JSON; nil = a locked text. `filesRefused` = it has files that don't open.
    struct OpenedBody {
        let status: SealStatus
        let content: String?
        var hasFiles = false
        var filesRefused = false
        var files: [SealedFile] = []
    }

    private func memo(
        _ store: ReferenceWritableKeyPath<SealedOpener, [RowKey: OpenedBody]>, _ key: RowKey, _ open: ([UInt32: Data]) -> OpenedBody
    ) -> OpenedBody {
        if let hit = lock.withLock({ () -> OpenedBody? in
            cacheReset()
            return self[keyPath: store][key]
        }) { return hit }
        let opened = open(key.row.rootId.map { ring.keys(rootId: $0) } ?? [:])
        lock.withLock { self[keyPath: store][key] = opened }
        report(opened.status, rootId: key.row.rootId)
        return opened
    }

    /// A row's body, with the files of one that has some.
    func body(_ body: String, row: SealedRow) -> OpenedBody {
        guard SealedEnvelope.isFileBody(body) else {
            let opened = self.body(body, rootId: row.rootId)
            return OpenedBody(status: opened.status, content: opened.text)
        }
        return memo(\.fileBodies, RowKey(row: row, content: body)) { keys in
            let opened = crypto.openFileBody(body, row: row, keys: keys)
            guard let text = opened.text else { return OpenedBody(status: opened.status, content: nil, hasFiles: true) }
            return OpenedBody(
                status: opened.status,
                content: SealedFileText.body(text, files: opened.files, stored: row.attachmentIds, crypto: crypto),
                hasFiles: true, filesRefused: opened.files == nil, files: opened.files ?? []
            )
        }
    }

    /// A row's card JSON, with the files of one that has some.
    func card(_ json: String, row: SealedRow) -> OpenedBody {
        guard SealedEnvelope.isFileCard(json) else {
            let opened = card(json, rootId: row.rootId)
            return OpenedBody(status: opened.status, content: opened.json)
        }
        return memo(\.fileCards, RowKey(row: row, content: json)) { keys in
            let opened = crypto.openFileCard(json, rootId: row.rootId ?? "", keys: keys)
            guard opened.status.isReadable else { return OpenedBody(status: opened.status, content: opened.json, hasFiles: true) }
            return OpenedBody(
                status: opened.status,
                content: SealedFileText.card(opened, stored: row.attachmentIds, crypto: crypto),
                hasFiles: true, filesRefused: opened.files == nil, files: opened.files ?? []
            )
        }
    }

    /// The ids of a card's own files, when it has some that open.
    func cardFiles(_ json: String, rootId: String?) -> [String]? {
        guard SealedEnvelope.isFileCard(json) else { return nil }
        let row = SealedRow(rootId: rootId, authorKind: "", authorId: nil, authorSessionId: nil, attachmentIds: nil)
        return card(json, row: row).files.map(\.id)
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

    /// #EXP-2969: what a row's message reads as.
    public struct Content: Sendable {
        /// "" when locked.
        public let body: String
        /// The opened card JSON, or its clear part.
        public let card: String?
        public let status: SealStatus
        public let cardStatus: SealStatus
        /// The body or the card names its own files: the row's list is not shown.
        public let hasFiles: Bool
        /// The card has files of its own / and they don't open.
        public let cardHasFiles: Bool
        public let cardFilesRefused: Bool
        /// What `SealedFiles` may open.
        public let files: [SealedFile]
    }

    /// A row's body + card JSON TEXT opened against the row: the one reader of
    /// contents with files. Any other content opens as it always did.
    public static func open(body: String, card: String?, row: SealedRow, opener: SealedOpener = .shared) -> Content {
        let text = opener.body(body, row: row)
        let opened = card.map { opener.card($0, row: row) }
        let status = worse(text.status, opened?.status)
        let files = status.isReadable ? text.files + (opened?.files ?? []) : []
        return Content(
            body: text.content ?? "", card: opened?.content ?? card, status: status, cardStatus: opened?.status ?? .plain,
            hasFiles: status.isReadable && (text.hasFiles || opened?.hasFiles == true),
            cardHasFiles: opened?.hasFiles ?? false, cardFilesRefused: opened?.filesRefused ?? false,
            files: files.filter { row.attachmentIds?.contains($0.id) == true }
        )
    }

    /// The text a bubble draws for a body (#EXP-1954): the opened text, or
    /// the locked placeholder copy, never the envelope.
    public static func shownBody(_ body: String, row: SealedRow, opener: SealedOpener = .shared) -> String {
        let opened = opener.body(body, row: row)
        return SealedPlaceholder.reason(opened.status).map(SealedPlaceholder.copy) ?? opened.content ?? ""
    }

    /// A digest entry (its card is already an object).
    public static func open(body: String, card: [String: Any]?, row: SealedRow, opener: SealedOpener = .shared) -> (body: String, card: [String: Any]?, status: SealStatus) {
        guard let card, card["sealed"] != nil,
              let data = try? JSONSerialization.data(withJSONObject: card, options: [.sortedKeys]),
              let json = String(data: data, encoding: .utf8) else {
            let text = opener.body(body, row: row)
            return (text.content ?? "", card, text.status)
        }
        let opened = open(body: body, card: json, row: row, opener: opener)
        let object = opened.card.flatMap { (try? JSONSerialization.jsonObject(with: Data($0.utf8))) as? [String: Any] }
        return (opened.body, object, opened.status)
    }

    /// An escalated `ask` mirror's `card.sealedCard` (contract addendum
    /// 2026-10-30: the origin card sealed to the mirror's tree), opened with
    /// that tree's key; nil = not a mirror carrying one, or not readable.
    public static func escalatedCard(_ card: String?, rootId: String?, opener: SealedOpener = .shared) -> String? {
        guard let json = escalatedEnvelope(card) else { return nil }
        let opened = opener.card(json, rootId: rootId)
        return opened.status == .opened ? opened.json : nil
    }

    /// The `sealedCard` of an `ask` mirror as it is stored; nil = it has none.
    static func escalatedEnvelope(_ card: String?) -> String? {
        guard let card, card.contains("\"sealedCard\""),
              let object = (try? JSONSerialization.jsonObject(with: Data(card.utf8))) as? [String: Any],
              object["kind"] as? String == "ask",
              let sealed = object["sealedCard"] as? [String: Any], sealed["sealed"] != nil,
              let data = try? JSONSerialization.data(withJSONObject: sealed, options: [.sortedKeys]),
              let json = String(data: data, encoding: .utf8) else { return nil }
        return json
    }

    /// #EXP-2969: `escalatedCard` read for the views. The mirror does not say
    /// which files the origin's row still names, so none is known to be gone.
    public static func escalated(_ card: String?, rootId: String?, opener: SealedOpener = .shared) -> Content? {
        guard let json = escalatedEnvelope(card) else { return nil }
        let listed = opener.cardFiles(json, rootId: rootId)
        let row = SealedRow(rootId: rootId, authorKind: "", authorId: nil, authorSessionId: nil, attachmentIds: listed)
        let opened = open(body: "", card: json, row: row, opener: opener)
        return opened.cardStatus == .opened ? opened : nil
    }

    static func worse(_ a: SealStatus, _ b: SealStatus?) -> SealStatus {
        guard let b else { return a }
        return a.isReadable ? b : a
    }
}
