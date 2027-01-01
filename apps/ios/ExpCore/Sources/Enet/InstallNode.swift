import Foundation
import os

// EXP-1457 step 1 / VAPP-37 / VAPP-40: every install runs an eNet node and
// registers it with the install registry. This file is binding-free (the
// pure registration + allowlist rules and the service over two small
// protocols), so it compiles and is tested without the xcframework;
// `EnetBinding.swift` plugs the real node in when it is linked (`ENET_NODE`).
// No message content yet (EXP-1458 / EXP-1459): the node only admits its
// teams' installs.

private let logger = Logger(subsystem: "at.exponential", category: "InstallNode")

/// The eNet crypto an install needs (the binding's free functions).
public protocol InstallCrypto: Sendable {
    /// Lowercase hex of the identity's ed25519 public key (its endpoint id).
    func endpointId(identity: Data) throws -> String
    /// The X25519 public key derived from the identity (`PushKeypair::derive`).
    func x25519Public(identity: Data) throws -> Data
    /// The identity's 64-byte ed25519 signature over `message`.
    func sign(identity: Data, message: Data) throws -> Data
}

/// A running eNet node, as far as the install registry is concerned.
public protocol InstallNodeDriver: AnyObject, Sendable {
    var endpointId: String { get }
    func allowedPeers() -> [String]
    func allow(peer: String) throws
    func revoke(peer: String) throws
    func shutdown() async
    /// VAPP-33: one chat message, returned once the peer acked it.
    func sendChat(peer: String, body: Data) async throws
    /// The node's next event; nil once it stopped. ONE consumer drains it
    /// (`InstallNodeService`'s pump), dispatching by tag.
    func nextEvent() async -> InstallNodeEvent?
    /// EXP-1531 connStats: how `peer` is reached right now, `direct` |
    /// `iroh_relay`; nil = no open connection.
    func pathKind(peer: String) -> String?
    /// EXP-1531: app foreground / network regained: the node re-probes the
    /// network and migrates its paths (iOS does not tell native code).
    func networkChange() async
}

/// The node events the app consumes (everything else is `other`).
public enum InstallNodeEvent: Sendable, Equatable {
    case chat(from: String, body: Data)
    case peerRefused(peer: String)
    /// EXP-1531: the LAST connection to `peer` closed (hung up, or the QUIC
    /// idle timeout found it dead).
    case peerDisconnected(peer: String)
    case other
}

struct InstallNodeNotRunning: Error {}

extension InstallNodeDriver {
    public func sendChat(peer: String, body: Data) async throws { throw InstallNodeNotRunning() }
    public func nextEvent() async -> InstallNodeEvent? { nil }
    public func pathKind(peer: String) -> String? { nil }
    public func networkChange() async {}
}

/// Why the install's identity changed.
public enum IdentityRotation: Equatable, Sendable {
    /// The person signed the last account out on this device.
    case signedOut
    /// A server removed this install.
    case removed
}

public enum InstallRegistration {
    public static let kind = InstallEntry.iosKind

    /// The server's own words for an install it removed (`installs.register`).
    public static let revokedMessage = "This install was revoked"

    /// Whether `error` is the server saying so, in its own error envelope.
    public static func wasRevoked(_ error: Error) -> Bool {
        guard case let TrpcError.httpError(403, raw) = error, let body = TrpcErrorBody.parse(raw) else { return false }
        return body.code == "FORBIDDEN" && body.message == revokedMessage
    }

    /// The UTF-8 string the install identity signs (#VAPP-37 wire contract).
    public static func message(userId: String, endpointId: String, x25519Public: String, signedAt: String) -> String {
        "exp-install-v1\n\(userId)\n\(endpointId)\n\(x25519Public)\n\(signedAt)"
    }

    /// ISO 8601 UTC with milliseconds, the form `Date.toISOString` prints.
    public static func signedAt(_ date: Date) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        formatter.timeZone = TimeZone(identifier: "UTC")
        return formatter.string(from: date)
    }

    /// The signed `installs.register` input for one account.
    public static func input(
        identity: Data,
        userId: String,
        crypto: InstallCrypto,
        label: String?,
        platform: String?,
        deviceId: String? = nil,
        now: Date
    ) throws -> RegisterInstallInput {
        let endpointId = try crypto.endpointId(identity: identity)
        let x25519 = base64Url(try crypto.x25519Public(identity: identity))
        let signedAt = signedAt(now)
        let text = message(userId: userId, endpointId: endpointId, x25519Public: x25519, signedAt: signedAt)
        let signature = try crypto.sign(identity: identity, message: Data(text.utf8))
        return RegisterInstallInput(
            kind: kind,
            label: label.map { String($0.prefix(64)) },
            platform: platform.map { String($0.prefix(32)) },
            endpointId: endpointId,
            x25519Public: x25519,
            signedAt: signedAt,
            signature: base64Url(signature),
            deviceId: deviceId
        )
    }

    /// RFC 4648 §5 base64url without padding.
    public static func base64Url(_ data: Data) -> String {
        data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }
}

public enum InstallAllowlist {
    /// The endpoint ids a node admits: every listed install but its own.
    public static func desired(_ lists: [[InstallEntry]], own: String) -> Set<String> {
        Set(lists.joined().map(\.endpointId)).subtracting([own])
    }

    /// What to allow and what to revoke to go from `current` to `desired`.
    public static func diff(current: Set<String>, desired: Set<String>) -> (allow: [String], revoke: [String]) {
        (desired.subtracting(current).sorted(), current.subtracting(desired).sorted())
    }
}

/// A signed-in account as the install node sees it.
public struct InstallAccount: Equatable, Sendable {
    public let accountId: String
    public let userId: String
    public let teamIds: [String]

    public init(accountId: String, userId: String, teamIds: [String]) {
        self.accountId = accountId
        self.userId = userId
        self.teamIds = teamIds
    }
}

/// The install's identity (the keychain in the app).
public struct InstallIdentitySource: Sendable {
    /// The identity, and whether THIS build minted it and the accounts' pin
    /// stores are not written for it yet (#EXP-1950 decision e).
    public let loadOrMint: @Sendable () -> (identity: Data, minted: Bool)?
    /// Forget it: the registry revoked its endpoint id.
    public let rotate: @Sendable () -> Void
    /// A minted identity: writes these accounts' empty pin stores (they are
    /// new installs, never existing ones), then clears the minted flag.
    public let minted: @Sendable (_ identity: Data, _ accountIds: [String]) -> Void

    public init(
        loadOrMint: @escaping @Sendable () -> (identity: Data, minted: Bool)?,
        rotate: @escaping @Sendable () -> Void,
        minted: @escaping @Sendable (_ identity: Data, _ accountIds: [String]) -> Void
    ) {
        self.loadOrMint = loadOrMint
        self.rotate = rotate
        self.minted = minted
    }

    /// Without install approval (tests, a build without the binding).
    public init(loadOrCreate: @escaping @Sendable () -> Data?, rotate: @escaping @Sendable () -> Void) {
        self.init(loadOrMint: { loadOrCreate().map { ($0, false) } }, rotate: rotate, minted: { _, _ in })
    }
}

/// Owns the install's ONE eNet node: started lazily on the first `sync`
/// (never on the main thread: an actor), registered with every signed-in
/// account's server, its access allowlist = the installs of every team those
/// accounts are in. Stopped once no account is left.
public actor InstallNodeService {
    private let registry: InstallsRegistry
    private let crypto: InstallCrypto
    private let identity: InstallIdentitySource
    private let startNode: @Sendable (Data) async throws -> InstallNodeDriver
    private let label: String?
    private let platform: String?
    private let now: @Sendable () -> Date
    /// Called after the identity rotated (the derived push key changed).
    private let onIdentityRotated: @Sendable (IdentityRotation) -> Void
    /// Locks the chat keys held now, before a removal rotates the identity.
    /// Given the accounts that removed this install, and whether the identity
    /// was lost without a removal. False = not saved: the
    /// identity stays and the pass is tried again.
    private let lockKeys: @Sendable (_ removed: Set<String>, _ lost: Bool) async -> Bool
    /// After a removal: the identity before it and the one that followed.
    private let onIdentityReplaced: @Sendable (_ old: Data, _ new: Data) -> Void
    /// The installs of earlier identities, signed off once approved again.
    private let oldInstalls: OldInstalls
    private var signingOff: Set<String> = []
    /// The person signed this account out here.
    private let onSignedOut: @Sendable (_ accountId: String) -> Void
    /// #EXP-2746: the `devices` row this install registers bound to on an
    /// account (the phone runner's, while it is on); nil = unbound.
    private var deviceBinding: @Sendable (String) -> String? = { _ in nil }

    private var node: InstallNodeDriver?
    /// VAPP-33: the ONE task draining `node.nextEvent()`.
    private var pump: Task<Void, Never>?
    /// Incoming steer envelopes, routed to the open viewer links.
    public nonisolated let steerInbox = SteerEnetInbox()
    /// Every event the pump does not route itself (no consumer yet besides
    /// the tests; bounded so an unread tap never grows).
    public nonisolated let otherEvents: AsyncStream<InstallNodeEvent>
    private nonisolated let otherEventsSink: AsyncStream<InstallNodeEvent>.Continuation
    private var accounts: [InstallAccount] = []
    /// accountId → installId, for accounts registered with this node's identity.
    private var installIds: [String: String] = [:]
    /// #EDE-114: the last `installs.list` per account and team (the catch-up's
    /// holders, the holder's access rule).
    private var registryLists: [String: [String: [InstallEntry]]] = [:]

    /// The installs the registry last listed for `accountId`, per team.
    public func registry(accountId: String) -> [String: [InstallEntry]] {
        registryLists[accountId] ?? [:]
    }

    public init(
        registry: InstallsRegistry,
        crypto: InstallCrypto,
        identity: InstallIdentitySource,
        label: String?,
        platform: String?,
        now: @escaping @Sendable () -> Date = { Date() },
        lockKeys: @escaping @Sendable (_ removed: Set<String>, _ lost: Bool) async -> Bool = { _, _ in true },
        oldInstalls: OldInstalls = .memory(),
        onIdentityReplaced: @escaping @Sendable (_ old: Data, _ new: Data) -> Void = { _, _ in },
        onSignedOut: @escaping @Sendable (_ accountId: String) -> Void = { _ in },
        onIdentityRotated: @escaping @Sendable (IdentityRotation) -> Void = { _ in },
        startNode: @escaping @Sendable (Data) async throws -> InstallNodeDriver
    ) {
        self.registry = registry
        self.crypto = crypto
        self.identity = identity
        self.label = label
        self.platform = platform
        self.now = now
        self.lockKeys = lockKeys
        self.oldInstalls = oldInstalls
        self.onIdentityReplaced = onIdentityReplaced
        self.onSignedOut = onSignedOut
        self.onIdentityRotated = onIdentityRotated
        self.startNode = startNode
        (otherEvents, otherEventsSink) = AsyncStream.makeStream(bufferingPolicy: .bufferingNewest(64))
    }

    public var endpointId: String? { node?.endpointId }

    public func installId(accountId: String) -> String? { installIds[accountId] }

    /// #EXP-2746: where `installs.register` reads the bound device from.
    public func setDeviceBinding(_ binding: @escaping @Sendable (String) -> String?) {
        deviceBinding = binding
    }

    /// #EXP-2746: the binding of `accountId` changed: registers again on the
    /// next pass (with the device, or without it = unbound).
    public func rebind(accountId: String) {
        installIds[accountId] = nil
    }

    /// The signed-in accounts and their teams changed (or the periodic
    /// refresh): starts the node if needed, registers every account not yet
    /// registered by this node, and reloads the allowlist. An empty list
    /// stops the node.
    /// #EXP-1623: true once the pass fully landed (node up, every account
    /// registered, every allowlist read); false = retry soon (`EnetRetry`).
    @discardableResult
    public func sync(_ accounts: [InstallAccount]) async -> Bool {
        self.accounts = accounts
        installIds = installIds.filter { id, _ in accounts.contains { $0.accountId == id } }
        registryLists = registryLists.filter { id, _ in accounts.contains { $0.accountId == id } }
        guard !accounts.isEmpty else {
            await stop()
            return true
        }
        // At most one rotation per pass: a second removal means something
        // else is wrong, and looping would mint identities forever.
        var replaced: Data?
        for attempt in 0..<2 {
            guard let loaded = identity.loadOrMint() else {
                logger.error("No install identity (keychain refused it): eNet stays off")
                return false
            }
            let seed = loaded.identity
            // Decision (e): every account's store is written BEFORE this new
            // identity registers for it (accounts without one are existing).
            if loaded.minted {
                // A new identity beside older chat keys (the old one is gone
                // without a removal): they are locked as well.
                if replaced == nil {
                    guard await lockKeys([], oldInstalls.holdsInstalls), oldInstalls.retire(removed: []) else { return false }
                }
                identity.minted(seed, accounts.map(\.accountId))
            }
            if let old = replaced, old != seed { onIdentityReplaced(old, seed) }
            replaced = nil
            guard await ensureNode(seed) != nil else { return false }
            let removed = await registerPending(seed: seed)
            if removed.isEmpty || attempt == 1 { break }
            guard await lockKeys(removed, false), oldInstalls.retire(removed: removed) else {
                logger.error("The chat keys could not be locked: the identity stays, tried again later")
                return false
            }
            logger.info("The registry revoked this install: rotating its identity")
            identity.rotate()
            replaced = seed
            installIds.removeAll()
            await stop()
            // What arrived for the old identity meanwhile.
            _ = await lockKeys(removed, false)
            onIdentityRotated(.removed)
        }
        let listed = await refreshAllowlist()
        return listed && accounts.allSatisfy { installIds[$0.accountId] != nil }
    }

    /// Reloads the allowlist from `installs.list` for every team of every
    /// account. A failed list keeps that team's current entries out of the
    /// revoke set (one flaky call must not cut every peer off).
    @discardableResult
    public func refreshAllowlist() async -> Bool {
        guard let node else { return false }
        var lists: [[InstallEntry]] = []
        var failed = false
        for account in accounts {
            for teamId in account.teamIds {
                do {
                    let list = try await registry.list(accountId: account.accountId, teamId: teamId)
                    lists.append(list)
                    registryLists[account.accountId, default: [:]][teamId] = list
                } catch {
                    failed = true
                    logger.error("installs.list failed: \(error.localizedDescription)")
                }
            }
        }
        let current = Set(node.allowedPeers())
        let desired = InstallAllowlist.desired(lists, own: node.endpointId)
        let (allow, revoke) = InstallAllowlist.diff(current: current, desired: desired)
        for peer in allow { try? node.allow(peer: peer) }
        if !failed {
            for peer in revoke { try? node.revoke(peer: peer) }
        }
        return !failed
    }

    /// One account signs out: on an explicit sign-out of THIS install the
    /// registry revokes it for that account (awaited before the credentials
    /// go), then the node drops that account's teams; the last account stops
    /// the node and forgets the identity (its endpoint id is revoked for
    /// good, so the next sign-in makes a new one).
    public func signOut(accountId: String, revoke: Bool) async {
        if revoke, let installId = installIds[accountId] {
            do {
                try await registry.revoke(accountId: accountId, installId: installId)
            } catch {
                logger.error("installs.revoke failed: \(error.localizedDescription)")
            }
        }
        installIds.removeValue(forKey: accountId)
        if revoke {
            oldInstalls.forget(accountId: accountId)
            onSignedOut(accountId)
        }
        let remaining = accounts.filter { $0.accountId != accountId }
        if remaining.isEmpty, revoke {
            await stop()
            identity.rotate()
            onIdentityRotated(.signedOut)
            accounts = []
            return
        }
        await sync(remaining)
    }

    public func stop() async {
        guard let node else { return }
        self.node = nil
        pump?.cancel()
        pump = nil
        await node.shutdown()
    }

    /// VAPP-33: one chat message over the running node.
    public func sendChat(peer: String, body: Data) async throws {
        guard let node else { throw InstallNodeNotRunning() }
        try await node.sendChat(peer: peer, body: body)
    }

    /// EXP-1531 connStats: how `peer` is reached right now (`direct` |
    /// `iroh_relay`), nil = no open connection or no node.
    public func pathKind(peer: String) -> String? {
        node?.pathKind(peer: peer)
    }

    /// EXP-1531: app foreground / network regained (a no-op without a node).
    public func networkChange() async {
        guard let node else { return }
        await node.networkChange()
    }

    /// Admit `peer` now (a steer device dials the viewer back) when the
    /// allowlist has not caught up yet; the next refresh keeps it only if
    /// the registry lists it.
    public func admit(peer: String) {
        guard let node, !node.allowedPeers().contains(peer) else { return }
        try? node.allow(peer: peer)
    }

    private func startPump(_ node: InstallNodeDriver) {
        pump?.cancel()
        let inbox = steerInbox
        let others = otherEventsSink
        pump = Task.detached(priority: .utility) {
            while !Task.isCancelled, let event = await node.nextEvent() {
                switch event {
                case let .chat(from, body):
                    if !inbox.deliver(from: from, body: body) { others.yield(event) }
                case let .peerRefused(peer):
                    logger.info("eNet refused \(peer.prefix(12), privacy: .public)")
                    others.yield(event)
                case let .peerDisconnected(peer):
                    // EXP-1531: every steer link joined to it ends now (the
                    // send-failure path), not after `staleMs`.
                    logger.info("eNet peer disconnected \(peer.prefix(12), privacy: .public)")
                    inbox.peerDisconnected(peer)
                    others.yield(event)
                case .other:
                    others.yield(event)
                }
            }
        }
    }

    private func ensureNode(_ seed: Data) async -> InstallNodeDriver? {
        if let node { return node }
        do {
            let started = try await startNode(seed)
            node = started
            startPump(started)
            logger.info("eNet node started: \(started.endpointId, privacy: .public)")
            return started
        } catch {
            logger.error("eNet node failed to start: \(String(describing: error), privacy: .public)")
            return nil
        }
    }

    /// The account's chain holds this phone under the identity it has now: its
    /// installs of earlier identities go there. One that fails stays for the
    /// next pass.
    public func approved(accountId: String) async {
        guard let current = installIds[accountId], !signingOff.contains(accountId) else { return }
        signingOff.insert(accountId)
        defer { signingOff.remove(accountId) }
        for installId in oldInstalls.waiting(accountId: accountId) where installId != current {
            do {
                try await registry.revoke(accountId: accountId, installId: installId)
            } catch let TrpcError.httpError(404, raw) where TrpcErrorBody.parse(raw)?.code == "NOT_FOUND" {
                // Gone there already.
            } catch {
                logger.error("The old install could not be signed off: \(error.localizedDescription)")
                continue
            }
            oldInstalls.signedOff(accountId: accountId, installId: installId)
        }
    }

    /// Registers every account this node has not registered yet. Returns
    /// those whose server answered that this install was revoked there. Any other
    /// refusal (a proxy's 403, say) changes nothing: the next pass asks again.
    private func registerPending(seed: Data) async -> Set<String> {
        var revoked: Set<String> = []
        for account in accounts where installIds[account.accountId] == nil {
            do {
                let input = try InstallRegistration.input(
                    identity: seed, userId: account.userId, crypto: crypto,
                    label: label, platform: platform, deviceId: deviceBinding(account.accountId), now: now()
                )
                let result = try await registry.register(accountId: account.accountId, input: input)
                installIds[account.accountId] = result.installId
                oldInstalls.registered(accountId: account.accountId, installId: result.installId)
            } catch let error where InstallRegistration.wasRevoked(error) {
                revoked.insert(account.accountId)
            } catch {
                // CONFLICT (another account on this server owns the endpoint),
                // offline, an old server: retried on the next pass.
                logger.error("installs.register failed: \(error.localizedDescription)")
            }
        }
        return revoked
    }
}
