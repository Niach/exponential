@testable import ExpCore
import Foundation
import XCTest

// EXP-1457 step 1: the install registration wire (VAPP-37 contract) and the
// node service's rules, over a fake registry and a fake node.
final class InstallNodeServiceTests: XCTestCase {
    func testMessageIsTheContractString() {
        XCTAssertEqual(
            InstallRegistration.message(userId: "u1", endpointId: "ab", x25519Public: "cd", signedAt: "2026-10-30T12:00:00.000Z"),
            "exp-install-v1\nu1\nab\ncd\n2026-10-30T12:00:00.000Z"
        )
    }

    func testSignedAtIsIsoUtcWithMilliseconds() {
        XCTAssertEqual(InstallRegistration.signedAt(Date(timeIntervalSince1970: 1_793_361_600.25)), "2026-10-30T12:00:00.250Z")
    }

    func testInputSignsTheMessageWithTheIdentity() throws {
        let crypto = FakeCrypto()
        let input = try InstallRegistration.input(
            identity: Data(repeating: 7, count: 32), userId: "u1", crypto: crypto,
            label: String(repeating: "x", count: 80), platform: "iOS 27.1",
            now: Date(timeIntervalSince1970: 1_793_361_600)
        )
        XCTAssertEqual(input.kind, "ios")
        XCTAssertEqual(input.endpointId, crypto.endpointId)
        XCTAssertEqual(input.x25519Public, "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE")
        XCTAssertEqual(input.signedAt, "2026-10-30T12:00:00.000Z")
        XCTAssertEqual(input.label?.count, 64)
        let signed = try XCTUnwrap(crypto.signed.last)
        XCTAssertEqual(String(data: signed, encoding: .utf8), InstallRegistration.message(
            userId: "u1", endpointId: crypto.endpointId, x25519Public: input.x25519Public, signedAt: input.signedAt
        ))
        XCTAssertEqual(input.signature, InstallRegistration.base64Url(FakeCrypto.signature))
    }

    func testRegisterInputOmitsAbsentOptionals() throws {
        let input = RegisterInstallInput(kind: "ios", label: nil, platform: nil, endpointId: "e", x25519Public: "x", signedAt: "s", signature: "g")
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(input)) as? [String: Any])
        XCTAssertEqual(Set(json.keys), ["kind", "endpointId", "x25519Public", "signedAt", "signature"])
    }

    func testAllowlistDiff() {
        let lists = [[entry("a"), entry("me")], [entry("b"), entry("a")]]
        let desired = InstallAllowlist.desired(lists, own: "me")
        XCTAssertEqual(desired, ["a", "b"])
        let (allow, revoke) = InstallAllowlist.diff(current: ["a", "gone"], desired: desired)
        XCTAssertEqual(allow, ["b"])
        XCTAssertEqual(revoke, ["gone"])
    }

    func testSyncStartsRegistersOnceAndLoadsEveryTeam() async throws {
        let registry = FakeRegistry(teams: ["t1": [entry("peer1"), entry("self")], "t2": [entry("peer2")]])
        let harness = Harness(registry: registry)
        let account = InstallAccount(accountId: "acc", userId: "u1", teamIds: ["t1", "t2"])
        await harness.service.sync([account])
        XCTAssertEqual(registry.registered.count, 1)
        XCTAssertEqual(harness.started.count, 1)
        XCTAssertEqual(Set(harness.node.allowedPeers()), ["peer1", "peer2"])
        let installId = await harness.service.installId(accountId: "acc")
        XCTAssertEqual(installId, "install-1")

        // The 10-minute refresh: no second register, a removed peer is revoked.
        registry.teams["t2"] = []
        await harness.service.sync([account])
        XCTAssertEqual(registry.registered.count, 1)
        XCTAssertEqual(harness.started.count, 1)
        XCTAssertEqual(harness.node.allowedPeers(), ["peer1"])
    }

    func testADamagedNoteOfTheInstallsCountsAsHoldingOne() {
        func notes(_ read: @escaping @Sendable () throws -> Data?) -> OldInstalls { OldInstalls(read: read, write: { _ in true }) }
        XCTAssertFalse(notes { nil }.holdsInstalls)
        XCTAssertFalse(notes { Data(#"{"current":{},"old":{}}"#.utf8) }.holdsInstalls)
        XCTAssertTrue(notes { Data(#"{"current":{"a":"i"},"old":{}}"#.utf8) }.holdsInstalls)
        XCTAssertTrue(notes { Data("damaged".utf8) }.holdsInstalls)
        XCTAssertTrue(notes { throw URLError(.noPermissionsToReadFile) }.holdsInstalls)
    }

    func testAFailedListNeverRevokes() async {
        let registry = FakeRegistry(teams: ["t1": [entry("peer1")]])
        let harness = Harness(registry: registry)
        let account = InstallAccount(accountId: "acc", userId: "u1", teamIds: ["t1"])
        await harness.service.sync([account])
        registry.failList = true
        await harness.service.refreshAllowlist()
        XCTAssertEqual(harness.node.allowedPeers(), ["peer1"])
    }

    // #EXP-1623 (Android #EXP-1590): a pass that did not fully land says so,
    // so the coordinator retries within seconds instead of 10 minutes.
    func testSyncReportsWhetherThePassLanded() async {
        let registry = FakeRegistry(teams: ["t1": [entry("peer1")]])
        registry.failRegister = true
        let harness = Harness(registry: registry)
        let account = InstallAccount(accountId: "acc", userId: "u1", teamIds: ["t1"])
        let failedRegister = await harness.service.sync([account])
        XCTAssertFalse(failedRegister)
        registry.failRegister = false
        registry.failList = true
        let failedList = await harness.service.sync([account])
        XCTAssertFalse(failedList)
        registry.failList = false
        let landed = await harness.service.sync([account])
        XCTAssertTrue(landed)
    }

    func testEnetRetryBacksOffToAMinuteThenRefreshes() {
        let refresh = InstallNodeCoordinator.refreshInterval
        XCTAssertEqual(EnetRetry.wait(failures: 0, refresh: refresh), refresh)
        XCTAssertEqual(
            (1...7).map { EnetRetry.wait(failures: $0, refresh: refresh) },
            [.seconds(1), .seconds(3), .seconds(10), .seconds(30), .seconds(60), .seconds(60), .seconds(60)]
        )
    }

    func testARevokedEndpointRotatesTheIdentityAndRegistersAgain() async {
        let registry = FakeRegistry(teams: [:])
        registry.forbidOnce = true
        let harness = Harness(registry: registry)
        await harness.service.sync([InstallAccount(accountId: "acc", userId: "u1", teamIds: [])])
        XCTAssertEqual(harness.rotations.count, 1)
        XCTAssertEqual(harness.started.count, 2)
        XCTAssertEqual(registry.registered.count, 1)
        XCTAssertNotEqual(harness.started[0], harness.started[1])
        XCTAssertEqual(harness.whys, [.removed])
        XCTAssertEqual(harness.events.prefix(2), ["lock", "rotate"])
    }

    /// Only the server's own "This install was revoked" is a removal.
    func testAnyOtherRefusalKeepsTheIdentityAndIsAskedAgain() async {
        let proxy = [
            TrpcError.httpError(403, "<html>Forbidden</html>"), .httpError(403, ""),
            .httpError(403, #"{"error":{"code":"FORBIDDEN"}}"#),
            .httpError(403, #"{"error":{"message":"No access","data":{"code":"FORBIDDEN"}}}"#),
            .httpError(403, #"{"message":"This install was revoked"}"#),
            .httpError(409, #"{"error":{"message":"This install was revoked","data":{"code":"CONFLICT"}}}"#),
            .httpError(426, #"{"error":{"message":"Update the app","data":{"code":"PRECONDITION_FAILED"}}}"#),
        ]
        for answer in proxy {
            let registry = FakeRegistry(teams: [:])
            registry.refuse("acc", answer)
            let harness = Harness(registry: registry)
            let account = InstallAccount(accountId: "acc", userId: "u1", teamIds: [])
            let landed = await harness.service.sync([account])
            XCTAssertFalse(landed, "\(answer)")
            XCTAssertEqual(harness.events, [], "\(answer)")
            XCTAssertEqual(harness.whys, [], "\(answer)")
            registry.refuse("acc", nil)
            let after = await harness.service.sync([account])
            XCTAssertTrue(after, "\(answer)")
            XCTAssertEqual(harness.started.count, 1, "\(answer)")
        }
    }

    func testTheIdentityStaysWhenTheLockCannotBeSaved() async {
        let registry = FakeRegistry(teams: [:])
        let harness = Harness(registry: registry)
        harness.locksSave = false
        registry.refuse("acc", FakeRegistry.revokedAnswer)
        let account = InstallAccount(accountId: "acc", userId: "u1", teamIds: [])
        let landed = await harness.service.sync([account])
        XCTAssertFalse(landed)
        XCTAssertEqual(harness.events, ["lock"])
        XCTAssertEqual(harness.rotations.count, 0)
        XCTAssertEqual(registry.revoked, [])
    }

    /// Two accounts on different servers, one removes this install: the other
    /// one's server lets the old identity go, then both register the new one.
    func testARemovalOnOneServerLocksOnceAndRegistersBothAgain() async {
        let registry = FakeRegistry(teams: [:])
        let harness = Harness(registry: registry)
        let accounts = [InstallAccount(accountId: "a1", userId: "u1", teamIds: []), InstallAccount(accountId: "a2", userId: "u2", teamIds: [])]
        registry.revoke(endpointId: String(repeating: "ab", count: 32), of: "a1")
        let landed = await harness.service.sync(accounts)
        XCTAssertTrue(landed)
        XCTAssertEqual(harness.events, ["lock", "rotate", "lock"])
        XCTAssertEqual(harness.removed, [["a1"], ["a1"]])
        XCTAssertEqual(harness.replacements, [harness.started])
        XCTAssertEqual(harness.whys, [.removed])
        XCTAssertEqual(registry.registered.count, 3)

        // The other account keeps the old install until it approves the phone
        // again; then it is signed off once, also after a restart.
        XCTAssertEqual(registry.revoked, [])
        await harness.service.approved(accountId: "a1")
        XCTAssertEqual(registry.revoked, [], "the account that removed it has none")
        let restarted = Harness(registry: registry, oldInstalls: harness.oldInstalls, identity: harness.started.last)
        await restarted.service.approved(accountId: "a2")
        XCTAssertEqual(registry.revoked, [], "not registered yet in this run")
        await restarted.service.sync(accounts)
        registry.failRevoke = true
        await restarted.service.approved(accountId: "a2")
        XCTAssertEqual(registry.revoked, [])
        registry.failRevoke = false
        await restarted.service.approved(accountId: "a2")
        await restarted.service.approved(accountId: "a2")
        XCTAssertEqual(registry.revoked, ["install-1"])
    }

    /// The identity is gone without a removal (its item was lost): the phone
    /// was registered before, so its place is lost even without a chat key.
    func testALostIdentityIsNotANewPhone() async {
        let old = OldInstalls.memory()
        let registry = FakeRegistry(teams: [:])
        let account = InstallAccount(accountId: "a1", userId: "u1", teamIds: [])
        for (round, seed) in [(1, UInt8(1)), (2, 2)] {
            let calls = Locked<[Bool]>([])
            let minted = Locked(true)
            let service = InstallNodeService(
                registry: registry, crypto: FakeCrypto(),
                identity: InstallIdentitySource(
                    loadOrMint: { (Data(repeating: seed, count: 32), minted.value) }, rotate: {}, minted: { _, _ in minted.mutate { $0 = false } }
                ),
                label: nil, platform: nil,
                lockKeys: { removed, lost in
                    XCTAssertEqual(removed, [])
                    calls.mutate { $0.append(lost) }
                    return true
                },
                oldInstalls: old, startNode: { _ in FakeNode(endpointId: "self") }
            )
            await service.sync([account])
            XCTAssertEqual(calls.value, [round == 2])
            XCTAssertEqual(registry.revoked, [])
            await service.approved(accountId: "a1")
            XCTAssertEqual(registry.revoked, round == 2 ? ["install-1"] : [])
        }
    }

    /// #EXP-1950 decision (e): a minted identity writes every account's pin
    /// store BEFORE it registers for them, once.
    func testAMintedIdentityWritesTheStoresBeforeItRegisters() async {
        let registry = FakeRegistry(teams: [:])
        let minted = Locked(true)
        let locked = Locked(0)
        let events = Locked<[String]>([])
        let seed = Data(repeating: 7, count: 32)
        let service = InstallNodeService(
            registry: registry,
            crypto: FakeCrypto(),
            identity: InstallIdentitySource(
                loadOrMint: { (seed, minted.value) },
                rotate: {},
                minted: { identity, accountIds in
                    XCTAssertEqual(identity, seed)
                    events.mutate { $0.append("stores \(accountIds.joined(separator: ","))+registered \(registry.registered.count)") }
                    minted.mutate { $0 = false }
                }
            ),
            label: nil,
            platform: nil,
            lockKeys: { removed, lost in
                XCTAssertFalse(lost)
                XCTAssertEqual(removed, [])
                locked.mutate { $0 += 1 }
                return locked.value > 1
            },
            startNode: { _ in FakeNode(endpointId: "self") }
        )
        let accounts = [InstallAccount(accountId: "a1", userId: "u1", teamIds: []), InstallAccount(accountId: "a2", userId: "u2", teamIds: [])]
        // Older chat keys are locked first: nothing goes on while that fails.
        let first = await service.sync(accounts)
        XCTAssertFalse(first)
        XCTAssertEqual(events.value, [])
        XCTAssertEqual(registry.registered.count, 0)
        await service.sync(accounts)
        await service.sync(accounts)
        XCTAssertEqual(locked.value, 2)
        XCTAssertEqual(events.value, ["stores a1,a2+registered 0"])
        XCTAssertEqual(registry.registered.count, 2)
    }

    func testSigningOutTheLastAccountRevokesStopsAndForgets() async {
        let registry = FakeRegistry(teams: ["t1": [entry("peer1")]])
        let harness = Harness(registry: registry)
        await harness.service.sync([InstallAccount(accountId: "acc", userId: "u1", teamIds: ["t1"])])
        await harness.service.signOut(accountId: "acc", revoke: true)
        XCTAssertEqual(registry.revoked, ["install-1"])
        XCTAssertTrue(harness.node.isShutDown)
        XCTAssertEqual(harness.rotations.count, 1)
        XCTAssertEqual(harness.whys, [.signedOut])
        XCTAssertEqual(harness.signedOutAccounts, ["acc"])
        XCTAssertEqual(harness.events, ["rotate"])
        let endpoint = await harness.service.endpointId
        XCTAssertNil(endpoint)
    }

    func testNoAccountsStopsTheNodeAndKeepsTheIdentity() async {
        let harness = Harness(registry: FakeRegistry(teams: [:]))
        await harness.service.sync([InstallAccount(accountId: "acc", userId: "u1", teamIds: [])])
        await harness.service.sync([])
        XCTAssertTrue(harness.node.isShutDown)
        XCTAssertEqual(harness.rotations.count, 0)
    }
}

private func entry(_ endpoint: String) -> InstallEntry {
    InstallEntry(installId: "i-\(endpoint)", userId: "u", kind: "ios", endpointId: endpoint, x25519Public: "x")
}

private final class FakeCrypto: InstallCrypto, @unchecked Sendable {
    static let signature = Data(repeating: 9, count: 64)
    let endpointId = String(repeating: "ab", count: 32)
    private let lock = NSLock()
    private var _signed: [Data] = []
    var signed: [Data] { lock.withLock { _signed } }

    func endpointId(identity: Data) throws -> String { identity == Data(repeating: 7, count: 32) ? endpointId : "self" }
    func x25519Public(identity: Data) throws -> Data { Data(repeating: 1, count: 32) }
    func sign(identity: Data, message: Data) throws -> Data {
        lock.withLock { _signed.append(message) }
        return Self.signature
    }
}

private final class FakeRegistry: InstallsRegistry, @unchecked Sendable {
    private let lock = NSLock()
    private var _teams: [String: [InstallEntry]]
    private var _registered: [RegisterInstallInput] = []
    private var _revoked: [String] = []
    private var _failList = false
    private var _forbidOnce = false
    private var _refusals: [String: TrpcError] = [:]
    private var _revokedIds: [String: String] = [:]

    /// The server's own answer for an install it removed.
    static let revokedAnswer = TrpcError.httpError(403, #"{"error":{"message":"This install was revoked","code":-32003,"data":{"code":"FORBIDDEN","httpStatus":403}}}"#)
    /// An account's server refuses every registration with this.
    func refuse(_ accountId: String, _ error: TrpcError?) { lock.withLock { _refusals[accountId] = error } }
    /// An account's server removed the install of this endpoint id.
    func revoke(endpointId: String, of accountId: String) { lock.withLock { _revokedIds[accountId] = endpointId } }
    private var _failRegister = false
    private var _failRevoke = false
    var failRevoke: Bool {
        get { lock.withLock { _failRevoke } }
        set { lock.withLock { _failRevoke = newValue } }
    }

    init(teams: [String: [InstallEntry]]) { _teams = teams }

    var teams: [String: [InstallEntry]] {
        get { lock.withLock { _teams } }
        set { lock.withLock { _teams = newValue } }
    }
    var registered: [RegisterInstallInput] { lock.withLock { _registered } }
    var revoked: [String] { lock.withLock { _revoked } }
    var failList: Bool {
        get { lock.withLock { _failList } }
        set { lock.withLock { _failList = newValue } }
    }
    var failRegister: Bool {
        get { lock.withLock { _failRegister } }
        set { lock.withLock { _failRegister = newValue } }
    }
    var forbidOnce: Bool {
        get { lock.withLock { _forbidOnce } }
        set { lock.withLock { _forbidOnce = newValue } }
    }

    func register(accountId: String, input: RegisterInstallInput) async throws -> RegisterInstallResult {
        try lock.withLock {
            if _forbidOnce {
                _forbidOnce = false
                throw Self.revokedAnswer
            }
            if _failRegister { throw URLError(.timedOut) }
            if let refusal = _refusals[accountId] { throw refusal }
            if _revokedIds[accountId] == input.endpointId { throw Self.revokedAnswer }
            _registered.append(input)
            return RegisterInstallResult(installId: "install-\(_registered.count)")
        }
    }

    func list(accountId: String, teamId: String) async throws -> [InstallEntry] {
        try lock.withLock {
            if _failList { throw URLError(.notConnectedToInternet) }
            return _teams[teamId] ?? []
        }
    }

    func revoke(accountId: String, installId: String) async throws {
        try lock.withLock {
            if _failRevoke { throw URLError(.timedOut) }
            _revoked.append(installId)
        }
    }
}

final class FakeNode: InstallNodeDriver, @unchecked Sendable {
    let endpointId: String
    private let lock = NSLock()
    private var peers: Set<String> = []
    private var _shutDown = false

    init(endpointId: String) { self.endpointId = endpointId }

    var isShutDown: Bool { lock.withLock { _shutDown } }
    func allowedPeers() -> [String] { lock.withLock { peers.sorted() } }
    func allow(peer: String) throws { _ = lock.withLock { peers.insert(peer) } }
    func revoke(peer: String) throws { _ = lock.withLock { peers.remove(peer) } }
    func shutdown() async { lock.withLock { _shutDown = true } }
}

/// A service over the fakes, recording node starts (by identity) and
/// identity rotations.
private final class Harness: @unchecked Sendable {
    let service: InstallNodeService
    private let lock = NSLock()
    private var identity: Data?
    private var _started: [Data] = []
    private var _rotations: [Data] = []
    private var _node: FakeNode?
    private var _whys: [IdentityRotation] = []
    /// What `lockKeys` did, in order with the rotations.
    private var _events: [String] = []
    private var _locksSave = true

    var whys: [IdentityRotation] { lock.withLock { _whys } }
    var events: [String] { lock.withLock { _events } }
    var locksSave: Bool {
        get { lock.withLock { _locksSave } }
        set { lock.withLock { _locksSave = newValue } }
    }
    private var _removed: [Set<String>] = []
    private var _replaced: [[Data]] = []
    private var _signedOut: [String] = []
    var removed: [Set<String>] { lock.withLock { _removed } }
    var replacements: [[Data]] { lock.withLock { _replaced } }
    var signedOutAccounts: [String] { lock.withLock { _signedOut } }
    private func replaced(_ old: Data, _ new: Data) { lock.withLock { _replaced.append([old, new]) } }
    private func signedOut(_ accountId: String) { lock.withLock { _signedOut.append(accountId) } }
    private func lockKeys(_ removed: Set<String>) -> Bool {
        lock.withLock {
            _removed.append(removed)
            _events.append("lock")
            return _locksSave
        }
    }
    private func rotated(_ why: IdentityRotation) { lock.withLock { _whys.append(why) } }

    var started: [Data] { lock.withLock { _started } }
    var rotations: [Data] { lock.withLock { _rotations } }
    var node: FakeNode { lock.withLock { _node! } }

    let oldInstalls: OldInstalls

    init(registry: FakeRegistry, oldInstalls: OldInstalls = .memory(), identity: Data? = Data(repeating: 7, count: 32)) {
        self.oldInstalls = oldInstalls
        self.identity = identity
        var service: InstallNodeService!
        let box = UnsafeBox()
        service = InstallNodeService(
            registry: registry,
            crypto: FakeCrypto(),
            identity: InstallIdentitySource(
                loadOrCreate: { box.harness!.loadOrCreate() },
                rotate: { box.harness!.rotate() }
            ),
            label: "iPhone",
            platform: "iOS 27.1",
            lockKeys: { removed, _ in box.harness!.lockKeys(removed) },
            oldInstalls: oldInstalls,
            onIdentityReplaced: { box.harness!.replaced($0, $1) },
            onSignedOut: { box.harness!.signedOut($0) },
            onIdentityRotated: { box.harness!.rotated($0) },
            startNode: { seed in box.harness!.start(seed) }
        )
        self.service = service
        box.harness = self
    }

    private func loadOrCreate() -> Data? {
        lock.withLock {
            if identity == nil { identity = Data((0..<32).map { _ in UInt8.random(in: 0...255) }) }
            return identity
        }
    }

    private func rotate() {
        lock.withLock {
            if let identity { _rotations.append(identity) }
            _events.append("rotate")
            identity = nil
        }
    }

    private func start(_ seed: Data) -> InstallNodeDriver {
        lock.withLock {
            _started.append(seed)
            let node = FakeNode(endpointId: seed == Data(repeating: 7, count: 32) ? "self" : "self-\(_started.count)")
            _node = node
            return node
        }
    }
}

private final class UnsafeBox: @unchecked Sendable {
    weak var harness: Harness?
}
