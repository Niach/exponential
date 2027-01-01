import Foundation
import GRDB

/// Drives `InstallNodeService` from the app's state: the signed-in accounts
/// and the teams in their local databases, checked every few seconds (cheap
/// local reads), so a sign-in, an account switch or a team join/leave syncs
/// the node within one tick; the allowlist reloads from the server on every
/// change and at least every 10 minutes. Runs on its own task, never on the
/// main thread.
public final class InstallNodeCoordinator: @unchecked Sendable {
    public static let refreshInterval: Duration = .seconds(600)
    private static let tick: Duration = .seconds(5)

    private let service: InstallNodeService
    private let auth: AuthRepository
    private let db: DatabaseManager
    private let lock = NSLock()
    private var task: Task<Void, Never>?
    // Accounts signing out: never re-registered while their credentials are
    // still around (the registry just revoked this endpoint for them).
    private var suppressed: Set<String> = []

    /// VAPP-33: the steer viewers' way onto this node.
    public let steer: SteerEnetCarrier?

    public init(service: InstallNodeService, auth: AuthRepository, db: DatabaseManager, steer: SteerEnetCarrier? = nil) {
        self.service = service
        self.steer = steer
        self.auth = auth
        self.db = db
    }

    /// #EDE-114: the node's incoming steer envelopes (the chat store's
    /// catch-up taps them ahead of the viewer links).
    public var steerInbox: SteerEnetInbox { service.steerInbox }

    /// This install's eNet endpoint (nil = no node).
    public func endpointId() async -> String? { await service.endpointId }

    /// One chat message to `peer` over the node (admitted first: it answers
    /// on its own stream).
    public func sendChat(peer: String, body: Data) async throws {
        await service.admit(peer: peer)
        try await service.sendChat(peer: peer, body: body)
    }

    /// The registry's installs of `accountId`'s teams, per team.
    public func registry(accountId: String) async -> [String: [InstallEntry]] {
        await service.registry(accountId: accountId)
    }

    /// This install's registry id on an account (nil until registered).
    public func installId(accountId: String) async -> String? {
        await service.installId(accountId: accountId)
    }

    /// #EXP-2746: the phone runner's `devices` row per account (nil =
    /// unbound), read on every `installs.register`. Set before `start()`:
    /// the first pass registers with it.
    public func setDeviceBinding(_ binding: @escaping @Sendable (String) -> String?) {
        lock.withLock { deviceBinding = binding }
    }

    private var deviceBinding: (@Sendable (String) -> String?)?

    /// #EXP-2746: `accountId`'s binding changed: the install registers again
    /// on the next tick.
    public func rebind(accountId: String) async {
        await service.rebind(accountId: accountId)
        wake()
    }

    public func start() {
        lock.withLock {
            guard task == nil else { return }
            let binding = deviceBinding
            task = Task.detached(priority: .utility) { [weak self] in
                if let binding { await self?.service.setDeviceBinding(binding) }
                var last: [InstallAccount]?
                var refreshedAt = ContinuousClock.now
                // #EXP-1623 (Android #EXP-1590): passes in a row that did not
                // fully land; > 0 retries on `EnetRetry`, not the 10 min refresh.
                var failures = 0
                while !Task.isCancelled {
                    guard let self else { return }
                    let current = self.snapshot()
                    let now = ContinuousClock.now
                    let wait = EnetRetry.wait(failures: failures, refresh: Self.refreshInterval)
                    if current != last || (!current.isEmpty && now - refreshedAt >= wait) || self.takeWake() {
                        last = current
                        refreshedAt = now
                        failures = await self.service.sync(current) ? 0 : failures + 1
                    }
                    try? await Task.sleep(for: Self.tick)
                }
            }
        }
    }

    public func stop() {
        lock.withLock {
            task?.cancel()
            task = nil
        }
        Task { await service.stop() }
    }

    /// EXP-1531: app foreground / network regained: the node re-probes the
    /// network and migrates its paths. Fire-and-forget, off the main thread.
    public func networkChange() {
        let service = service
        // #EXP-1623: the network that just came back is usually why the last
        // pass failed: the next tick re-runs it.
        lock.withLock { wakePending = true }
        Task.detached(priority: .utility) { await service.networkChange() }
    }

    private var wakePending = false

    /// #EDE-97: a writer waits for this install's registration: the next
    /// tick re-runs the pass.
    public func wake() {
        lock.withLock { wakePending = true }
    }

    private func takeWake() -> Bool {
        lock.withLock {
            defer { wakePending = false }
            return wakePending
        }
    }

    /// An explicit sign-out of this install from one account: revokes the
    /// install there. Await it BEFORE the credentials are dropped (the call
    /// needs the bearer token).
    public func signOut(accountId: String) async {
        lock.withLock { _ = suppressed.insert(accountId) }
        await service.signOut(accountId: accountId, revoke: true)
    }

    /// The account approved this phone under its current identity.
    public func approved(accountId: String) async { await service.approved(accountId: accountId) }

    private func snapshot() -> [InstallAccount] {
        let signedIn = auth.accounts.filter { $0.token != nil }
        let ids = Set(signedIn.map(\.id))
        let skip = lock.withLock { () -> Set<String> in
            suppressed.formIntersection(ids)
            return suppressed
        }
        return signedIn
            .filter { !skip.contains($0.id) }
            .compactMap { account -> InstallAccount? in
                guard let userId = account.userId else { return nil }
                let teams = (try? db.poolIfOpen(forAccountId: account.id)?.read { db in
                    try String.fetchAll(db, sql: "SELECT id FROM teams ORDER BY id")
                }) ?? []
                return InstallAccount(accountId: account.id, userId: userId, teamIds: teams)
            }
            .sorted { $0.accountId < $1.accountId }
    }
}

/// #EXP-1623 (Android `EnetRetry`, #EXP-1590): a node pass that did not fully
/// land (start, `installs.register` or `installs.list` failed) retries within
/// seconds, backing off to a minute, instead of waiting the 10 min refresh.
public enum EnetRetry {
    public static let backoff: [Duration] = [.seconds(1), .seconds(3), .seconds(10), .seconds(30), .seconds(60)]

    public static func wait(failures: Int, refresh: Duration) -> Duration {
        failures <= 0 ? refresh : backoff[min(failures, backoff.count) - 1]
    }
}
