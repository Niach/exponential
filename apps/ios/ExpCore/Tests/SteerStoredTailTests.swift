@testable import ExpCore
import XCTest

/// Seals by wrapping (`exp-sealed:v1:<epoch>:<text>`), opens with a key.
struct TailFakeCrypto: SealedCrypto {
    var canSeal = true
    var isAvailable: Bool { true }
    func installKey(identity: Data) throws -> (secret: Data, publicKey: String) { (Data(), "") }
    func generateTreeKey() -> GeneratedTreeKey { GeneratedTreeKey(secret: Data(), publicKey: "") }
    func wrap(installPublic: String, treeSecret: Data) throws -> String { "" }
    func unwrap(installSecret: Data, wrapped: String) throws -> Data { Data() }
    func sealBody(treePublicKey: String, epoch: UInt32, text: String) throws -> String {
        guard canSeal else { throw SealedCryptoError.unavailable }
        return "exp-sealed:v1:\(epoch):\(text)"
    }
    func openBody(_ body: String, keys: [UInt32: Data]) -> OpenedText {
        guard body.hasPrefix("exp-sealed:v1:") else { return .plain(body) }
        let rest = body.dropFirst("exp-sealed:v1:".count)
        guard let colon = rest.firstIndex(of: ":"), let epoch = UInt32(rest[..<colon]) else {
            return OpenedText(status: .malformed, epoch: nil, text: nil)
        }
        guard keys[epoch] != nil else { return OpenedText(status: .noKey, epoch: epoch, text: nil) }
        return OpenedText(status: .opened, epoch: epoch, text: String(rest[rest.index(after: colon)...]))
    }
    func sealCard(treePublicKey: String, epoch: UInt32, cardJson: String) throws -> String { cardJson }
    func openCard(_ cardJson: String, keys: [UInt32: Data]) -> OpenedCardJson {
        OpenedCardJson(status: .plain, epoch: nil, json: cardJson)
    }
}

/// #PERF-9 STORED TAILS: gone since #EXP-2709; a sign-out still deletes
/// the files an older build left behind.
final class SteerStoredTailTests: XCTestCase {
    func testRemoveAccountsDeletesOnlyThoseAccountsTails() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("tails-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = SteerStoredTailStore(directory: dir)
        for account in ["acct-1", "acct-2"] {
            let folder = store.folder(accountId: account)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try Data("x".utf8).write(to: folder.appendingPathComponent("s.tail"))
        }
        store.removeAccounts(["acct-2"])
        store.drain()
        XCTAssertFalse(FileManager.default.fileExists(atPath: store.folder(accountId: "acct-2").path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: store.folder(accountId: "acct-1").appendingPathComponent("s.tail").path))
    }
}
