@testable import ExpCore
import Foundation
import GRDB
import XCTest

// #VAPP-342 (app-actions.json `sealedWrites`): an app's typed
// `exponential_sessions_send` leaves sealed like the composer's send, then
// runs as the same tools/call (`AppSealedAction`, the web's
// `sendSealedAction`): into a keyed tree the text is an envelope that opens
// to the press's text, every other arg untouched; a card's answer is
// re-sealed inside the card; no sealer, a locked card = nothing leaves.
final class AppSealedActionTests: XCTestCase {
    private struct StubCrypto: SealedCrypto {
        var isAvailable = true
        func installKey(identity: Data) throws -> (secret: Data, publicKey: String) { (Data(repeating: 1, count: 32), "install-public") }
        func generateTreeKey() -> GeneratedTreeKey { GeneratedTreeKey(secret: Data(repeating: 2, count: 32), publicKey: "new-tree") }
        func wrap(installPublic: String, treeSecret: Data) throws -> String { "wrapped:\(installPublic)" }
        func unwrap(installSecret: Data, wrapped: String) throws -> Data { Data() }
        func sealBody(treePublicKey: String, epoch: UInt32, text: String) throws -> String { "exp-sealed:\(treePublicKey):\(epoch):\(text)" }
        func openBody(_ body: String, keys: [UInt32: Data]) -> OpenedText { .plain(body) }
        /// The envelope `{kind, sealed}`, its `sealed` = the stand-in body of the card.
        func sealCard(treePublicKey: String, epoch: UInt32, cardJson: String) throws -> String {
            let kind = (try? JSONSerialization.jsonObject(with: Data(cardJson.utf8)) as? [String: Any])?["kind"] ?? NSNull()
            let envelope: [String: Any] = ["kind": kind, "sealed": try sealBody(treePublicKey: treePublicKey, epoch: epoch, text: cardJson)]
            return String(decoding: try JSONSerialization.data(withJSONObject: envelope, options: [.sortedKeys]), as: UTF8.self)
        }

        /// A card sealed to `tree-key` opens; any other key is not held here.
        func openCard(_ cardJson: String, keys: [UInt32: Data]) -> OpenedCardJson {
            guard let object = try? JSONSerialization.jsonObject(with: Data(cardJson.utf8)) as? [String: Any],
                  let sealed = object["sealed"] as? String else { return OpenedCardJson(status: .plain, epoch: nil, json: cardJson) }
            guard let inner = Self.open(.string(sealed), key: "tree-key") else { return OpenedCardJson(status: .noKey, epoch: nil, json: cardJson) }
            return OpenedCardJson(status: .opened, epoch: 2, json: inner)
        }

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

    func testANameOnlyNewRootLeavesAsSealedName() async throws {
        var calls: [[String: CardJSON]] = []
        let args: [String: CardJSON] = ["teamId": .string("t"), "deviceId": .string("d"), "name": .string("Watch")]
        _ = try await AppSealedAction.run(name: "exponential_sessions_send", args: args, accountId: accountId, sealer: sealer) {
            calls.append($0)
            return self.answer(#"{"sessionId":"new-root"}"#)
        }
        let sent = try XCTUnwrap(calls.first)
        XCTAssertEqual(StubCrypto.open(sent["sealedName"], key: "new-tree"), "Watch")
        XCTAssertNil(sent["name"], "the name never leaves in clear")
        XCTAssertNil(sent["text"])
        XCTAssertNotNil(sent["seal"])
    }

    /// A tree read (`exponential_sessions get`'s JSON text) holding `card` as message m1.
    private func tree(_ card: [String: Any], answeredAt: Any = NSNull()) throws -> CardJSON {
        let tree: [String: Any] = [
            "root": ["id": "keyed"],
            "messages": [
                ["id": "m0", "sessionId": "keyed", "answeredAt": NSNull(), "card": ["kind": "question", "question": "old?"]],
                ["id": "m1", "sessionId": "keyed", "answeredAt": answeredAt, "card": card],
                ["id": "m2", "sessionId": "keyed", "answeredAt": NSNull(), "card": NSNull()],
            ],
        ]
        return answer(String(decoding: try JSONSerialization.data(withJSONObject: tree), as: UTF8.self))
    }

    private func sealedPlan(key: String = "tree-key") throws -> [String: Any] {
        let plan = #"{"kind":"plan","title":"Ship it","steps":[]}"#
        return ["kind": "plan", "sealed": "exp-sealed:\(key):2:\(plan)"]
    }

    func testAnAnswerToASealedCardIsResealedInsideTheCard() async throws {
        let read = try tree(try sealedPlan())
        var calls: [[String: CardJSON]] = []
        var finds: [String?] = []
        let args: [String: CardJSON] = [
            "sessionId": .string("keyed"),
            "answer": .object(["decision": .string("approved"), "fresh": .bool(true), "feedback": .string("ship the secret")]),
        ]
        _ = try await AppSealedAction.run(
            name: "exponential_sessions_send", args: args, accountId: accountId, sealer: sealer,
            findCard: { sessionId, messageId in
                finds.append(messageId)
                return AppSealedAction.cardInTree(read, sessionId: sessionId, messageId: messageId)
            }
        ) {
            calls.append($0)
            return self.answer(#"{"sessionId":"keyed"}"#)
        }
        XCTAssertEqual(finds, [nil], "no messageId: the newest unanswered question or plan")
        let sent = try XCTUnwrap(calls.first)
        guard case let .object(answer)? = sent["answer"] else { return XCTFail("no answer") }
        XCTAssertEqual(Set(answer.keys), ["messageId", "decision", "fresh", "sealedCard"])
        XCTAssertEqual(answer["messageId"], .string("m1"))
        XCTAssertEqual(answer["decision"], .string("approved"))
        guard case let .object(envelope)? = answer["sealedCard"] else { return XCTFail("no sealedCard") }
        XCTAssertEqual(envelope["kind"], .string("plan"))
        let opened = try XCTUnwrap(StubCrypto.open(envelope["sealed"], key: "tree-key"))
        let card = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(opened.utf8)) as? [String: Any])
        XCTAssertEqual(card["title"] as? String, "Ship it")
        XCTAssertEqual(card["decision"] as? String, "approved")
        XCTAssertEqual(card["feedback"] as? String, "ship the secret", "the feedback lives inside the sealed card")
        XCTAssertEqual(sent["sessionId"], .string("keyed"))
    }

    func testAnAnswerToAPlaintextCardGoesAsGiven() async throws {
        let read = try tree(["kind": "question", "question": "Go?"])
        var sent: [String: CardJSON]?
        let args: [String: CardJSON] = ["sessionId": .string("keyed"), "answer": .object(["messageId": .string("m1"), "answers": .array([.string("Yes")])])]
        _ = try await AppSealedAction.run(
            name: "exponential_sessions_send", args: args, accountId: accountId, sealer: sealer,
            findCard: { AppSealedAction.cardInTree(read, sessionId: $0, messageId: $1) }
        ) {
            sent = $0
            return self.answer(#"{"sessionId":"keyed"}"#)
        }
        XCTAssertEqual(sent, args)
    }

    func testALockedCardOrNoCardInAKeyedTreeFailsAndNothingIsSent() async throws {
        let locked = try tree(try sealedPlan(key: "other-key"))
        let empty = answer(#"{"root":{"id":"keyed"},"messages":[]}"#)
        for read in [locked, empty] {
            var called = false
            do {
                _ = try await AppSealedAction.run(
                    name: "exponential_sessions_send",
                    args: ["sessionId": .string("keyed"), "answer": .object(["decision": .string("approved")]), "text": .string("go")],
                    accountId: accountId, sealer: sealer,
                    findCard: { AppSealedAction.cardInTree(read, sessionId: $0, messageId: $1) }
                ) { _ in
                    called = true
                    return .null
                }
                XCTFail("an answer that cannot be sealed must fail")
            } catch {
                XCTAssertEqual(error as? SealedOnlyError, SealedOnlyError())
            }
            XCTAssertFalse(called, "nothing leaves in clear")
        }
    }

    func testCardInTreePicksTheNamedOrNewestUnansweredCard() throws {
        let read = try tree(try sealedPlan(), answeredAt: "2026-12-07")
        XCTAssertEqual(AppSealedAction.cardInTree(read, sessionId: "keyed", messageId: nil)?.id, "m0", "m1 is answered, m2 holds no card")
        XCTAssertEqual(AppSealedAction.cardInTree(read, sessionId: "keyed", messageId: "m1")?.id, "m1")
        XCTAssertEqual(AppSealedAction.cardInTree(read, sessionId: "keyed", messageId: "m1")?.rootId, "keyed")
        XCTAssertNil(AppSealedAction.cardInTree(read, sessionId: "other", messageId: nil))
        XCTAssertNil(AppSealedAction.cardInTree(answer("Session not found"), sessionId: "keyed", messageId: nil))
    }
}
