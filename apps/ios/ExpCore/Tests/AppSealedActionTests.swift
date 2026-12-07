@testable import ExpCore
import Foundation
import GRDB
import XCTest

// #VAPP-342 (app-actions.json `sealedWrites`): an app's typed
// `exponential_sessions_send` leaves sealed like the composer's send, then
// runs as the same tools/call (`AppSealedAction`, the web's
// `sendSealedAction`): into a keyed tree the text is an envelope that opens
// to the press's text, every other arg untouched; no sealer = nothing leaves.
final class AppSealedActionTests: XCTestCase {
    private struct StubCrypto: SealedCrypto {
        func installKey(identity: Data) throws -> (secret: Data, publicKey: String) { (Data(repeating: 1, count: 32), "install-public") }
        func generateTreeKey() -> GeneratedTreeKey { GeneratedTreeKey(secret: Data(repeating: 2, count: 32), publicKey: "new-tree") }
        func wrap(installPublic: String, treeSecret: Data) throws -> String { "wrapped:\(installPublic)" }
        func unwrap(installSecret: Data, wrapped: String) throws -> Data { Data() }
        func sealBody(treePublicKey: String, epoch: UInt32, text: String) throws -> String { "exp-sealed:\(treePublicKey):\(epoch):\(text)" }
        func openBody(_ body: String, keys: [UInt32: Data]) -> OpenedText { .plain(body) }
        func sealCard(treePublicKey: String, epoch: UInt32, cardJson: String) throws -> String { cardJson }
        func openCard(_ cardJson: String, keys: [UInt32: Data]) -> OpenedCardJson { OpenedCardJson(status: .plain, epoch: nil, json: cardJson) }

        /// The stand-in envelope's plaintext for `key` (nil = not sealed to it).
        static func open(_ body: CardJSON?, key: String) -> String? {
            guard case let .string(text)? = body, text.hasPrefix("exp-sealed:\(key):") else { return nil }
            return String(text.split(separator: ":", maxSplits: 3, omittingEmptySubsequences: false)[3])
        }
    }

    private final class Keys: SessionKeysRegistry, @unchecked Sendable {
        func sendTarget(accountId: String, agentId: String?, appId: String?) async throws -> ServerSendTarget {
            ServerSendTarget(rootId: nil, epoch: nil, publicKey: nil)
        }
        func create(accountId: String, input: CreateTreeKeyInput) async throws {}
        func mine(accountId: String, installId: String, rootIds: [String]?) async throws -> [HeldTreeKey] { [] }
        func pending(accountId: String, installId: String) async throws -> [PendingTreeKey] { [] }
        func wrap(accountId: String, installId: String, wraps: [PendingTreeKeyWrap]) async throws {}
        func publicKeys(accountId: String, rootIds: [String]) async throws -> [TreePublicKey] { [] }
        func requestKey(accountId: String, rootId: String) async throws -> RequestKeyResult { RequestKeyResult(state: "noHost") }
    }

    private let accountId = "vapp-342-account"
    private var db: DatabaseManager!
    private var sealer: SessionSealer!

    override func setUp() async throws {
        db = DatabaseManager()
        let pool = try db.pool(forAccountId: accountId)
        try DatabaseManager.runMigrations(on: pool)
        let row = #"{"id":"keyed","team_id":"t","user_id":"u","device_id":"d","seal_public_key":"tree-key","seal_epoch":2,"created_at":"x","updated_at":"x"}"#
        try await pool.write { conn in try JSONDecoder().decode(SessionEntity.self, from: Data(row.utf8)).save(conn) }
        let crypto = StubCrypto()
        sealer = SessionSealer(
            holder: TreeKeyHolder(
                keys: Keys(), installs: nil, crypto: crypto, ring: SealedKeyRing(persistence: .memory),
                identity: { Data(repeating: 3, count: 32) }, installId: { _ in "install-me" }
            ),
            opener: SealedOpener(crypto: crypto, ring: SealedKeyRing(persistence: .memory)),
            db: db,
            userId: { _ in "u" }
        )
    }

    override func tearDown() {
        db.closePool(forAccountId: accountId)
        DatabaseManager.deleteFiles(forAccountId: accountId)
    }

    private func answer(_ text: String, isError: Bool = false) -> CardJSON {
        .object(["content": .array([.object(["type": .string("text"), "text": .string(text)])]), "isError": .bool(isError)])
    }

    func testAMessageIntoAKeyedTreeLeavesSealedOtherArgsUntouched() async throws {
        var calls: [[String: CardJSON]] = []
        let args: [String: CardJSON] = [
            "sessionId": .string("keyed"), "text": .string("[Wohnung Watch] stop"), "wakeOn": .array([.string("pr:1")]),
        ]
        let result = try await AppSealedAction.run(name: "exponential_sessions_send", args: args, accountId: accountId, sealer: sealer) {
            calls.append($0)
            return self.answer(#"{"sessionId":"keyed","messageId":"m"}"#)
        }
        XCTAssertEqual(result, answer(#"{"sessionId":"keyed","messageId":"m"}"#))
        XCTAssertEqual(calls.count, 1)
        let sent = try XCTUnwrap(calls.first)
        XCTAssertEqual(StubCrypto.open(sent["text"], key: "tree-key"), "[Wohnung Watch] stop", "the envelope opens to the press's text")
        XCTAssertNotEqual(sent["text"], .string("[Wohnung Watch] stop"))
        XCTAssertEqual(sent["sessionId"], .string("keyed"))
        XCTAssertEqual(sent["wakeOn"], .array([.string("pr:1")]))
        XCTAssertNil(sent["name"])
        XCTAssertEqual(Set(sent.keys), ["sessionId", "text", "wakeOn"])
    }

    func testANewRootsNameLeavesAsSealedNameWithItsKey() async throws {
        var calls: [[String: CardJSON]] = []
        let args: [String: CardJSON] = [
            "teamId": .string("t"), "deviceId": .string("d"), "name": .string("Watch"), "text": .string("go"),
            "issueIds": .array([.string("EXP-1")]),
        ]
        _ = try await AppSealedAction.run(name: "exponential_sessions_send", args: args, accountId: accountId, sealer: sealer) {
            calls.append($0)
            return self.answer(#"{"sessionId":"new-root"}"#)
        }
        let sent = try XCTUnwrap(calls.first)
        XCTAssertEqual(StubCrypto.open(sent["text"], key: "new-tree"), "go")
        XCTAssertEqual(StubCrypto.open(sent["sealedName"], key: "new-tree"), "Watch")
        XCTAssertNil(sent["name"], "the name never leaves in clear")
        XCTAssertNotNil(sent["seal"], "a new root carries its key")
        XCTAssertEqual(sent["issueIds"], .array([.string("EXP-1")]))
        XCTAssertEqual(sent["deviceId"], .string("d"))
    }

    func testNoSealerMeansTheCallIsNeverMade() async {
        var called = false
        do {
            _ = try await AppSealedAction.run(
                name: "exponential_sessions_send", args: ["sessionId": .string("keyed"), "text": .string("hi")],
                accountId: accountId, sealer: nil
            ) { _ in
                called = true
                return .null
            }
            XCTFail("a send that cannot be sealed must fail")
        } catch {
            XCTAssertEqual(error as? SealedOnlyError, SealedOnlyError())
        }
        XCTAssertFalse(called, "nothing leaves in clear")
    }

    func testACallThatDoesNotSealRunsAsGiven() async throws {
        let args: [String: CardJSON] = ["sessionId": .string("keyed"), "stop": .bool(true)]
        var sent: [String: CardJSON]?
        _ = try await AppSealedAction.run(name: "exponential_sessions_send", args: args, accountId: accountId, sealer: nil) {
            sent = $0
            return .null
        }
        XCTAssertEqual(sent, args)
    }

    func testARefusedResultThrowsAndAStaleTreeIsResealedOnce() async throws {
        var calls = 0
        let result = try await AppSealedAction.run(
            name: "exponential_sessions_send", args: ["sessionId": .string("keyed"), "text": .string("hi")],
            accountId: accountId, sealer: sealer
        ) { _ in
            calls += 1
            return calls == 1 ? self.answer(staleTreeRefusal, isError: true) : self.answer(#"{"sessionId":"keyed"}"#)
        }
        XCTAssertEqual(calls, 2)
        XCTAssertEqual(result, answer(#"{"sessionId":"keyed"}"#))

        do {
            _ = try await AppSealedAction.run(
                name: "exponential_sessions_send", args: ["sessionId": .string("keyed"), "text": .string("hi")],
                accountId: accountId, sealer: sealer
            ) { _ in self.answer("Session not found", isError: true) }
            XCTFail("a refused call must throw")
        } catch {
            XCTAssertEqual(error.localizedDescription, "Session not found")
        }
    }
}
