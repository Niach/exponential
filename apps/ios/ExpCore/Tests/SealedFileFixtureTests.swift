#if ENET_NODE
@testable import ExpCore
import CryptoKit
import Foundation
import XCTest

// #EXP-2969: packages/domain-contract/fixtures/sealed-file.json replayed
// through ExpCore's own types over the binding, and what the views make of it.
final class SealedFileFixtureTests: XCTestCase {
    static func fixture(_ name: String = "sealed-file") throws -> [String: Any] {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { url.deleteLastPathComponent() }
        url.appendPathComponent("packages/domain-contract/fixtures/\(name).json")
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    static func keys() throws -> [UInt32: Data] { try SealedContentFixtureTests.keys(fixture("sealed-content")) }

    private func cases(_ key: String) throws -> [[String: Any]] { try XCTUnwrap(try Self.fixture()[key] as? [[String: Any]]) }

    static func file(_ raw: [String: Any]) -> SealedFile {
        func object(_ raw: [String: Any]) -> SealedFileObject {
            SealedFileObject(
                attachmentId: raw["attachmentId"] as! String, fileId: raw["fileId"] as! String, key: raw["key"] as! String,
                size: (raw["size"] as! NSNumber).uint64Value
            )
        }
        return SealedFile(
            object: object(raw), name: raw["name"] as! String, contentType: raw["type"] as! String,
            width: raw["width"] as? Int, height: raw["height"] as? Int, durationMs: raw["durationMs"] as? Int,
            poster: (raw["poster"] as? [String: Any]).map(object)
        )
    }

    private static func row(_ raw: [String: Any], stored: [String]? = nil) -> SealedRow {
        SealedRow(
            rootId: raw["rootId"] as? String, authorKind: raw["authorKind"] as? String ?? "", authorId: raw["authorId"] as? String,
            authorSessionId: raw["authorSessionId"] as? String, attachmentIds: stored
        )
    }

    /// `wrongMessage` reads like any other refusal here.
    private static func status(_ raw: Any?) -> String? { raw as? String == "wrongMessage" ? "refused" : raw as? String }

    private func opener(_ rootId: String) throws -> SealedOpener {
        let ring = SealedKeyRing(persistence: .memory)
        ring.add(try Self.keys().map { (rootId, $0.key, $0.value) })
        return SealedOpener(crypto: EnetSealedCrypto(), ring: ring)
    }

    func testMessageCases() throws {
        let keys = try Self.keys()
        for c in try cases("messageCases") {
            let name = c["name"] as! String
            let raw = c["row"] as! [String: Any]
            let body = c["body"] as! String
            let opened = EnetSealedCrypto().openFileBody(body, row: Self.row(raw), keys: keys)
            XCTAssertEqual(opened.status.rawValue, Self.status(c["status"]), name)
            XCTAssertEqual(opened.text, c["text"] as? String, name)
            let files = (c["files"] as? [[String: Any]])?.map(Self.file)
            XCTAssertEqual(opened.files, files, name)

            // What a bubble reads.
            guard SealedEnvelope.isFileBody(body) else { continue }
            let rootId = raw["rootId"] as! String
            let shown = SealedMessage.open(
                body: body, card: nil as String?, row: Self.row(raw, stored: files?.map(\.id) ?? []), opener: try opener(rootId)
            )
            XCTAssertEqual(shown.status.rawValue, Self.status(c["status"]), name)
            guard let text = c["text"] as? String else {
                XCTAssertEqual(shown.body, "", name)
                XCTAssertTrue(shown.files.isEmpty, name)
                continue
            }
            let split = SealedFileText.splitRefused(shown.body)
            XCTAssertEqual(split.refused, files == nil, name)
            if let files {
                let parsed = SteerImageMessage.parse(shown.body)
                XCTAssertEqual(Set(parsed.attachmentIds + parsed.files.map(\.id)), Set(files.map(\.id)), name)
                XCTAssertEqual(shown.files, files, name)
            } else {
                XCTAssertEqual(split.text, text.trimmingCharacters(in: .whitespacesAndNewlines), name)
                XCTAssertTrue(shown.files.isEmpty, name)
            }
        }
    }

    func testCardCases() throws {
        let keys = try Self.keys()
        for c in try cases("cardCases") {
            let name = c["name"] as! String
            let rootId = c["rootId"] as! String
            let json = try SealedContentFixtureTests.json(c["card"]!)
            let opened = EnetSealedCrypto().openFileCard(json, rootId: rootId, keys: keys)
            XCTAssertEqual(opened.status.rawValue, Self.status(c["status"]), name)
            XCTAssertEqual(try SealedContentFixtureTests.object(opened.json), c["opened"] as? NSDictionary, name)
            XCTAssertEqual(opened.files, (c["files"] as? [[String: Any]])?.map(Self.file), name)
            XCTAssertEqual(opened.answerFiles, c["answerFiles"] as? [String] ?? [], name)

            guard SealedEnvelope.isFileCard(json), opened.status == .opened else { continue }
            let stored = opened.files?.map(\.id) ?? []
            let row = SealedRow(rootId: rootId, authorKind: "agent", authorId: nil, authorSessionId: nil, attachmentIds: stored)
            let content = SealedMessage.open(body: "", card: json, row: row, opener: try opener(rootId))
            let card = try XCTUnwrap(TreeMessageCard(opened: content), name)
            XCTAssertEqual(card.sealedFiles, opened.files == nil ? .refused : .listed, name)
            XCTAssertEqual(card.answerAttachments.map(\.id), (opened.files ?? []).map(\.id).filter(opened.answerFiles.contains), name)
        }
    }

    func testAGoneFileIsNamedByNothing() throws {
        let c = try cases("messageCases")[0]
        let raw = c["row"] as! [String: Any]
        let ids = (c["files"] as! [[String: Any]]).map { $0["attachmentId"] as! String }
        let opener = try opener(raw["rootId"] as! String)
        func open(_ stored: [String]?) -> SealedMessage.Content {
            SealedMessage.open(body: c["body"] as! String, card: nil as String?, row: Self.row(raw, stored: stored), opener: opener)
        }
        // The row names one of two, and one the message does not hold.
        let one = open([ids[1], "aaaaaaaa-0000-4000-8000-000000000009"])
        XCTAssertEqual(one.body, """
            Here are the pictures

            ![image](/api/attachments/\(SealedFileText.goneId))
            [clip.mp4](/api/attachments/\(ids[1]))
            """)
        XCTAssertEqual(one.files.map(\.id), [ids[1]])
        XCTAssertTrue(one.hasFiles)
        // A row whose list is not known (a chat list's copy) opens nothing.
        let none = open(nil)
        XCTAssertFalse(ids.contains { none.body.contains($0) })
        XCTAssertTrue(none.files.isEmpty)
    }

    func testTheRefusedLineIsTheApprovedOne() throws {
        let copy = try XCTUnwrap(try Self.fixture()["copy"] as? [String: String])
        XCTAssertEqual(SealedFileText.refused, copy["filesRefused"])
        XCTAssertTrue(SealedFileText.splitRefused(SealedFileText.refused) == ("", true))
        XCTAssertTrue(SealedFileText.splitRefused("Hi\n\n\(SealedFileText.refused)") == ("Hi", true))
        XCTAssertTrue(SealedFileText.splitRefused("Hi \(SealedFileText.refused)") == ("Hi \(SealedFileText.refused)", false))
    }

    func testTypeAndNameCases() throws {
        for c in try cases("typeCases") {
            let shown = EnetSealedCrypto().fileDisplay(c["type"] as! String)
            XCTAssertEqual(shown.kind.rawValue, c["display"] as? String)
            XCTAssertEqual(shown.type, c["shownAs"] as? String)
        }
        for c in try cases("nameCases") {
            XCTAssertEqual(EnetSealedCrypto().cleanFileName(c["name"] as! String), c["clean"] as? String)
        }
    }

    func testThePlayersNameFollowsTheType() {
        func name(_ name: String, _ type: String) -> String {
            SealedFiles.fileName(SealedFileInfo(
                id: "a", name: name, display: EnetSealedCrypto().fileDisplay(type), width: nil, height: nil, durationMs: nil, hasPoster: false
            ))
        }
        XCTAssertEqual(name("clip.mp4", "video/mp4"), "clip.mp4")
        XCTAssertEqual(name("clip.m3u8", "video/mp4"), "clip.m3u8.mp4")
        XCTAssertEqual(name("note", "audio/mpeg"), "note.mp3")
        XCTAssertEqual(name("plan.pdf", "application/pdf"), "plan.pdf")
    }

    func testNothingOfAKeyOrANameIsPrinted() throws {
        let file = Self.file(try XCTUnwrap(try cases("messageCases")[0]["files"] as? [[String: Any]])[0])
        for text in ["\(file)", String(reflecting: file), "\(file.object)", "\([file])"] {
            XCTAssertFalse(text.contains(file.object.key))
            XCTAssertFalse(text.contains(file.name))
        }
        var dumped = ""
        dump(file, to: &dumped)
        XCTAssertFalse(dumped.contains(file.object.key) || dumped.contains(file.name))
    }

    // MARK: - Stored files

    static func content(_ size: Int) -> Data { Data((0..<size).map { UInt8((($0 * 31) + ($0 >> 8) + 7) & 255) }) }

    func testStoredFileCases() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        for c in try cases("fileCases") where c["sealed"] is String {
            let stored = folder.appendingPathComponent("stored")
            try SealedContentFixtureTests.hex(c["sealed"]).write(to: stored)
            let size = c["size"] as! Int
            let object = SealedFileObject(attachmentId: "a", fileId: c["fileId"] as! String, key: c["key"] as! String, size: UInt64(size))
            let target = folder.appendingPathComponent("opened")
            try EnetSealedCrypto().openFile(object, source: stored, target: target)
            XCTAssertEqual(try Data(contentsOf: target), Self.content(size), c["name"] as! String)
            XCTAssertEqual(EnetSealedCrypto().storedBytes(object), UInt64(c["sealedBytes"] as! Int))
            try FileManager.default.removeItem(at: target)
        }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path), ["stored"])
    }
}
#endif
