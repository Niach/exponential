import Foundation
import XCTest
@testable import ExpCore

/// #ERR-59: typed text outlives the process. A "process" is a journal and a
/// writer over the same folder; the next one starts with nothing else.
@MainActor
final class ComposerDraftJournalTests: XCTestCase {
    private actor Server {
        var rows: [String: String] = [:]
        var online = false
        func setOnline(_ on: Bool) { online = on }
        func upsert(_ key: String, _ text: String) throws {
            guard online else { throw URLError(.notConnectedToInternet) }
            rows[key] = text
        }
        func delete(_ key: String) throws {
            guard online else { throw URLError(.notConnectedToInternet) }
            rows[key] = nil
        }
    }

    private let key = "session:chat-1"
    private let folder = FileManager.default.temporaryDirectory.appendingPathComponent("drafts-\(UUID().uuidString)")
    private let server = Server()

    override func tearDown() async throws { try? FileManager.default.removeItem(at: folder) }

    private func process() async -> (ComposerDraftWriter, ComposerDraftJournal) {
        let server = server
        let journal = ComposerDraftJournal(directory: folder, delay: .milliseconds(5))
        let writer = ComposerDraftWriter(
            transport: .init(
                upsert: { _, key, text in try await server.upsert(key, text) },
                delete: { key in try await server.delete(key) }
            ),
            debounce: .seconds(60), journal: journal
        )
        await writer.restored()
        return (writer, journal)
    }

    private var files: [String] { (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? [] }

    func testTextTheServerNeverTookIsBackAfterAKill() async {
        let (first, disk) = await process()
        first.write(key: key, teamId: "t", text: "a long thought\nüber zwei Zeilen")
        await disk.flush()
        let (second, _) = await process()
        XCTAssertEqual(second.local(key), "a long thought\nüber zwei Zeilen")
    }

    func testTypedBeforeTheTeamIsKeptAndSentOnceItIsKnown() async {
        await server.setOnline(true)
        let (writer, disk) = await process()
        writer.write(key: key, teamId: "", text: "early", now: true)
        await writer.flush(key)
        await disk.flush()
        var rows = await server.rows
        XCTAssertEqual(rows, [:])
        let (second, _) = await process()
        XCTAssertEqual(second.local(key), "early")
        second.team(key, teamId: "t")
        await second.flush(key)
        rows = await server.rows
        XCTAssertEqual(rows[key], "early")
    }

    func testALandedDraftLeavesNoFile() async {
        await server.setOnline(true)
        let (writer, disk) = await process()
        writer.write(key: key, teamId: "t", text: "kept")
        await disk.flush()
        XCTAssertEqual(files.count, 1)
        await writer.flush(key)
        await disk.flush()
        XCTAssertEqual(files, [])
    }

    func testAKillBetweenSendAndTheOutboxKeepsTheText() async {
        let (first, disk) = await process()
        first.write(key: key, teamId: "t", text: "send me")
        first.holdForSend(key)
        first.write(key: key, teamId: "t", text: "", now: true)
        await disk.flush()
        let (second, _) = await process()
        XCTAssertEqual(second.local(key), "send me")
    }

    func testAStoredSendClearsTheDraftForGoodOfflineToo() async {
        let (first, disk) = await process()
        first.write(key: key, teamId: "t", text: "send me")
        first.holdForSend(key)
        first.write(key: key, teamId: "t", text: "", now: true)
        first.sendSettled(key)
        await disk.flush()
        let (second, _) = await process()
        XCTAssertEqual(second.local(key), "")
    }

    func testASignOutDeletesTheDrafts() async {
        let (writer, disk) = await process()
        writer.write(key: key, teamId: "t", text: "private")
        await disk.flush()
        writer.forget()
        await disk.flush()
        XCTAssertEqual(files, [])
        XCTAssertNil(writer.local(key))
    }
}
