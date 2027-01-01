import Foundation

// EXP-1459: sealed session content on iOS (the wire contract is
// packages/domain-contract/fixtures/sealed-content.json, its $comment the
// spec). Bodies, cards, sealed titles and digest previews travel as
// envelopes sealed to the session TREE's key; this install opens them with
// the tree secrets it holds (`TreeKeyHolder` fetches them wrapped to its
// install key and keeps them in the shared keychain). A body without the
// `exp-sealed:` prefix is plaintext and stays legal.

/// Why a message is locked (sealed-content.json `placeholder.reasons`).
public enum LockedReason: String, Sendable, Equatable {
    /// No wrap for this install yet: opens by itself once a holder wraps it.
    case noKey
    /// A newer version, malformed or refused: never opens here.
    case unreadable
}

/// THE locked state ×4 (sealed-content.json `placeholder`).
public enum SealedPlaceholder {
    /// The lock concept the transcript pill shows.
    public static let icon = "ui-private"
    /// The locked pill's test id (web `SEALED_LOCKED_TEST_ID`).
    public static let testId = "sealed-locked"

    public static func copy(_ reason: LockedReason) -> String {
        switch reason {
        case .noKey: "Waiting for the key"
        case .unreadable: "Can't be opened here"
        }
    }

    /// `placeholder.reasons`: plain/opened = not locked.
    public static func reason(_ status: SealStatus) -> LockedReason? {
        switch status {
        case .plain, .opened: nil
        case .noKey: .noKey
        case .unsupported, .malformed, .refused: .unreadable
        }
    }
}

/// What opening sealed content gave (the fixture's spelling).
public enum SealStatus: String, Sendable, Equatable {
    case plain, opened, noKey, unsupported, malformed, refused

    /// The content is readable (`text` / the full card).
    public var isReadable: Bool { self == .plain || self == .opened }
}

public struct OpenedText: Equatable, Sendable {
    public let status: SealStatus
    public let epoch: UInt32?
    /// Set for plain and opened only.
    public let text: String?

    public init(status: SealStatus, epoch: UInt32?, text: String?) {
        self.status = status
        self.epoch = epoch
        self.text = text
    }

    public static func plain(_ text: String) -> OpenedText { OpenedText(status: .plain, epoch: nil, text: text) }
}

public struct OpenedCardJson: Equatable, Sendable {
    public let status: SealStatus
    public let epoch: UInt32?
    /// The full card (plain / opened) or the clear part alone.
    public let json: String

    public init(status: SealStatus, epoch: UInt32?, json: String) {
        self.status = status
        self.epoch = epoch
        self.json = json
    }
}

public struct GeneratedTreeKey: Sendable {
    public let secret: Data
    public let publicKey: String

    public init(secret: Data, publicKey: String) {
        self.secret = secret
        self.publicKey = publicKey
    }
}

/// eNet's sealed-content functions (the binding; a fake in tests).
public protocol SealedCrypto: Sendable {
    /// False without the binding: nothing opens and nothing is sealed.
    var isAvailable: Bool { get }
    /// The install's X25519 keypair, derived from its identity
    /// (`PushKeypair::derive`; public = base64url, as `installs.x25519_public`).
    func installKey(identity: Data) throws -> (secret: Data, publicKey: String)
    func generateTreeKey() -> GeneratedTreeKey
    func wrap(installPublic: String, treeSecret: Data) throws -> String
    func unwrap(installSecret: Data, wrapped: String) throws -> Data
    func sealBody(treePublicKey: String, epoch: UInt32, text: String) throws -> String
    func openBody(_ body: String, keys: [UInt32: Data]) -> OpenedText
    func sealCard(treePublicKey: String, epoch: UInt32, cardJson: String) throws -> String
    func openCard(_ cardJson: String, keys: [UInt32: Data]) -> OpenedCardJson

    // #EXP-2969: messages and cards with files (`SealedFileContent.swift`,
    // with a default for a build that can't open any).
    func openFileBody(_ body: String, row: SealedRow, keys: [UInt32: Data]) -> OpenedFileBody
    func openFileCard(_ cardJson: String, rootId: String, keys: [UInt32: Data]) -> OpenedFileCard
    func sealFileCard(
        treePublicKey: String, epoch: UInt32, rootId: String, cardJson: String, files: [SealedFile], answerFiles: [String]
    ) throws -> String
    func fileDisplay(_ contentType: String) -> SealedFileDisplay
    func cleanFileName(_ name: String) -> String
    /// How long the stored file of `object` is.
    func storedBytes(_ object: SealedFileObject) -> UInt64
    func openFile(_ object: SealedFileObject, source: URL, target: URL) throws
}

public enum SealedEnvelope {
    public static let bodyPrefix = "exp-sealed:"

    public static func isSealedBody(_ body: String) -> Bool { body.hasPrefix(bodyPrefix) }

    /// A card JSON that MAY carry a sealed part (cheap pre-check before the FFI).
    public static func mayBeSealedCard(_ json: String) -> Bool { json.contains("\"sealed\"") }
}

// ── a tree that moved on (sealed-content.json `staleTree`) ─────────────────

/// #FEED-250: the server's CONFLICT for a key write (inline `seal` or
/// `sessionKeys.create`) into a tree that already moved on. A writer that
/// gets it resolves the tree from the server and re-seals once by itself.
public let staleTreeRefusal = "This chat's encryption key changed. Try again in a moment."

private let olderStaleTreeRefusal = try! NSRegularExpression(pattern: #"^The tree is at epoch \d+$"#)

/// The refusal, or what older servers said (`The tree is at epoch N`).
public func isStaleTreeRefusal(_ message: String?) -> Bool {
    guard let message, !message.isEmpty else { return false }
    if message == staleTreeRefusal { return true }
    return olderStaleTreeRefusal.firstMatch(in: message, range: NSRange(message.startIndex..., in: message)) != nil
}

// ── sealed by default (sealed-content.json `clearTree`) ───────────────────

/// #EDE-97: a writer that cannot seal fails the send with it (the
/// failed-action toast's description); the draft stays.
public let noKeyRefusal = "This chat is end-to-end encrypted and this device holds no key for it yet. Try again in a moment."
/// The server's refusal of a key for a tree an outside MCP client started.
public let clearTreeRefusal = "This chat stays in clear: an MCP client outside Exponential started it"
/// How long a writer waits for its key holder / a keyless tree's key.
public let sealHolderWait: Duration = .milliseconds(20_000)
public let sealKeyWait: Duration = .milliseconds(20_000)

/// The send that could not be sealed: nothing left this install.
public struct SealRefusal: LocalizedError, Equatable, Sendable {
    public init() {}
    public var errorDescription: String? { noKeyRefusal }
}

/// Where a writer's text goes: `clear` = a clear_tree root, `new` = the send
/// creates the root, `keyed`, `keyless` = an existing root without a key.
public enum SendTree: String, Sendable, CaseIterable { case clear, new, keyed, keyless }
/// This process's key holder: `late` = it comes up within the wait.
public enum SendHolder: String, Sendable, CaseIterable { case ready, late, none }
/// What the text goes out as; `failed` = nothing leaves.
public enum SendWire: String, Sendable, CaseIterable { case plain, inline, create, sealed, failed }

/// #EDE-97: no silent plaintext: only a clear tree takes it; everything else
/// seals or fails (`noKeyRefusal`). `reader` = this install may key a keyless
/// tree; `keyArrives` = the device's claim keyed it within the wait.
public func sendWire(tree: SendTree, holder: SendHolder, reader: Bool = false, keyArrives: Bool = false) -> SendWire {
    if tree == .clear { return .plain }
    if holder == .none { return .failed }
    switch tree {
    case .clear: return .plain
    case .new: return .inline
    case .keyed: return .sealed
    case .keyless: return reader ? .create : keyArrives ? .sealed : .failed
    }
}

// ── a keyless tree's key (sealed-content.json `clearTree.keylessCases`, #EXP-1960) ──

/// How often a writer tries `sessionKeys.create` on a blip, and the backoff unit.
public let sealCreateAttempts = 3
public let sealCreateRetry: Duration = .milliseconds(500)
/// The server's refusal of a wrap for an install that is not a reader.
public let wrapRefusal = "A wrap names an install that is not a reader"

/// A failed `sessionKeys.create`, read from its tRPC error.
public enum CreateFailure: String, Sendable, CaseIterable { case clear, stale, notReader, wrapRefused, refused, transient }
/// `sessionKeys.requestKey`'s answer; `notFound` = a real NOT_FOUND, `error` = no answer.
public enum RequestKeyAnswer: String, Sendable, CaseIterable { case keyed, clear, requested, noHost, notFound, error }
/// What a writer does next with a keyless tree.
public enum KeylessStep: String, Sendable, CaseIterable { case plain, serverKey, requestKey, retryOwn, retry, failed, sealed, wait }

/// tRPC error codes that are an answer, not a blip (a refusal is never retried).
private let refusalCodes: Set<String> = [
    "BAD_REQUEST", "UNAUTHORIZED", "FORBIDDEN", "NOT_FOUND", "CONFLICT", "PRECONDITION_FAILED",
    "PAYLOAD_TOO_LARGE", "UNPROCESSABLE_CONTENT", "METHOD_NOT_SUPPORTED",
]

/// A failed `sessionKeys.create` from its tRPC error code + message (no
/// code = no answer: a network blip).
public func createFailure(code: String?, message: String?) -> CreateFailure {
    if message == clearTreeRefusal { return .clear }
    if isStaleTreeRefusal(message) || code == "CONFLICT" { return .stale }
    if message == wrapRefusal { return .wrapRefused }
    if code == "NOT_FOUND" { return .notReader }
    if let code, refusalCodes.contains(code) { return .refused }
    return .transient
}

/// #EXP-1960: what a writer does after a failed create. Never a silent wait.
public func keylessStep(failure: CreateFailure, attempt: Int = 1, ownOnly: Bool = false) -> KeylessStep {
    switch failure {
    case .clear: .plain
    case .stale: .serverKey
    case .notReader: .requestKey
    case .wrapRefused: ownOnly ? .requestKey : .retryOwn
    case .refused: .failed
    case .transient: attempt < sealCreateAttempts ? .retry : .failed
    }
}

/// #EXP-1960: what a writer does after asking the tree's device for its key.
public func keylessStep(answer: RequestKeyAnswer) -> KeylessStep {
    switch answer {
    case .keyed: .sealed
    case .clear: .plain
    case .noHost: .failed
    case .requested, .notFound, .error: .wait
    }
}

// ── rotation (sealed-content.json `rotation`, #EXP-1951) ──────────────────

/// What a holder does with the answer of a rotation's `sessionKeys.create`.
public enum RotationAfter: String, Sendable, CaseIterable { case adopt, reread, leave, retry }

/// The epoch a holder creates for a root that is due (`stepCases`), nil =
/// nothing to rotate here: `flagged` = the root's `seal_rotate_epoch`,
/// `current` = its `seal_epoch` as this install knows it, `held` = this
/// install holds the current epoch's secret, `left` = the server refused
/// this (root, epoch) before.
public func rotationEpoch(flagged: UInt32?, current: UInt32?, held: Bool, left: Bool = false) -> UInt32? {
    guard let flagged, let current, current == flagged, held, !left, current < 2_147_483_647 else { return nil }
    return current + 1
}

/// `answerCases`: `failure` = `createFailure` of the rotation's create, nil = created.
public func rotationAfter(_ failure: CreateFailure?) -> RotationAfter {
    switch failure {
    case nil: .adopt
    case .stale: .reread
    case .transient: .retry
    default: .leave
    }
}

public enum SealedCryptoError: Error, Equatable {
    case unavailable
}

/// The crypto when this build does not link eNet: plaintext passes, sealed
/// content stays locked, writes refuse (the caller sends plaintext).
public struct UnavailableSealedCrypto: SealedCrypto {
    public init() {}
    public var isAvailable: Bool { false }
    public func installKey(identity: Data) throws -> (secret: Data, publicKey: String) { throw SealedCryptoError.unavailable }
    public func generateTreeKey() -> GeneratedTreeKey { GeneratedTreeKey(secret: Data(), publicKey: "") }
    public func wrap(installPublic: String, treeSecret: Data) throws -> String { throw SealedCryptoError.unavailable }
    public func unwrap(installSecret: Data, wrapped: String) throws -> Data { throw SealedCryptoError.unavailable }
    public func sealBody(treePublicKey: String, epoch: UInt32, text: String) throws -> String { throw SealedCryptoError.unavailable }
    public func openBody(_ body: String, keys: [UInt32: Data]) -> OpenedText {
        SealedEnvelope.isSealedBody(body) ? OpenedText(status: .noKey, epoch: nil, text: nil) : .plain(body)
    }
    public func sealCard(treePublicKey: String, epoch: UInt32, cardJson: String) throws -> String { throw SealedCryptoError.unavailable }
    public func openCard(_ cardJson: String, keys: [UInt32: Data]) -> OpenedCardJson {
        guard var object = (try? JSONSerialization.jsonObject(with: Data(cardJson.utf8))) as? [String: Any],
              object["sealed"] != nil else {
            return OpenedCardJson(status: .plain, epoch: nil, json: cardJson)
        }
        object.removeValue(forKey: "sealed")
        let clear = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]))
            .flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
        return OpenedCardJson(status: .noKey, epoch: nil, json: clear)
    }
}

#if ENET_NODE
/// The full binding's sealed-content functions (exponential-net-ffi).
public struct EnetSealedCrypto: SealedCrypto {
    public init() {}
    public var isAvailable: Bool { true }

    public func installKey(identity: Data) throws -> (secret: Data, publicKey: String) {
        let pair = try pushKeypairDerive(identity: identity)
        return (pair.secret, InstallRegistration.base64Url(pair.public))
    }

    public func generateTreeKey() -> GeneratedTreeKey {
        let key = ExpCore.generateTreeKey()
        return GeneratedTreeKey(secret: key.secret, publicKey: key.publicKey)
    }

    public func wrap(installPublic: String, treeSecret: Data) throws -> String {
        try wrapTreeKey(installPublic: installPublic, treeSecret: treeSecret)
    }

    public func unwrap(installSecret: Data, wrapped: String) throws -> Data {
        try unwrapTreeKey(installSecret: installSecret, wrapped: wrapped)
    }

    public func sealBody(treePublicKey: String, epoch: UInt32, text: String) throws -> String {
        try ExpCore.sealBody(treePublicKey: treePublicKey, epoch: epoch, text: text)
    }

    public func openBody(_ body: String, keys: [UInt32: Data]) -> OpenedText {
        guard SealedEnvelope.isSealedBody(body) else { return .plain(body) }
        do {
            let opened = try ExpCore.openBody(body: body, keys: Self.epochKeys(keys))
            return OpenedText(status: SealStatus(opened.status), epoch: opened.epoch, text: opened.text)
        } catch {
            return OpenedText(status: .malformed, epoch: nil, text: nil)
        }
    }

    public func sealCard(treePublicKey: String, epoch: UInt32, cardJson: String) throws -> String {
        try ExpCore.sealCard(treePublicKey: treePublicKey, epoch: epoch, cardJson: cardJson)
    }

    public func openCard(_ cardJson: String, keys: [UInt32: Data]) -> OpenedCardJson {
        guard SealedEnvelope.mayBeSealedCard(cardJson) else {
            return OpenedCardJson(status: .plain, epoch: nil, json: cardJson)
        }
        do {
            let opened = try ExpCore.openCard(cardJson: cardJson, keys: Self.epochKeys(keys))
            return OpenedCardJson(status: SealStatus(opened.status), epoch: opened.epoch, json: opened.cardJson)
        } catch {
            return UnavailableSealedCrypto().openCard(cardJson, keys: [:]).withStatus(.malformed)
        }
    }

    static func epochKeys(_ keys: [UInt32: Data]) -> [EnetEpochKey] {
        keys.filter { $0.value.count == 32 }.map { EnetEpochKey(epoch: $0.key, secret: $0.value) }
    }
}

extension SealStatus {
    init(_ status: EnetSealStatus) {
        switch status {
        case .plain: self = .plain
        case .opened: self = .opened
        case .noKey: self = .noKey
        case .unsupported: self = .unsupported
        case .malformed: self = .malformed
        case .refused: self = .refused
        }
    }
}
#endif

extension OpenedCardJson {
    func withStatus(_ status: SealStatus) -> OpenedCardJson { OpenedCardJson(status: status, epoch: epoch, json: json) }
}

/// The crypto this build links.
public enum SealedCryptoFactory {
    public static func make() -> SealedCrypto {
        #if ENET_NODE
        EnetSealedCrypto()
        #else
        UnavailableSealedCrypto()
        #endif
    }
}
