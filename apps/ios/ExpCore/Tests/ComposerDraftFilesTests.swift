import XCTest
@testable import ExpCore

/// #EXP-3045 (composer-draft.json `state.attachmentIds`): no saved draft loses
/// a file the composer has not loaded.
@MainActor
final class ComposerDraftFilesTests: XCTestCase {
    private typealias Answer = ComposerDraftFiles.Answer<String>

    func testIdsStayInTheDraftUntilTheirFileIsThere() async {
        let files = ComposerDraftFiles()
        files.expect(["a", "b", "c"])
        XCTAssertEqual(files.saved(landed: []), ["a", "b", "c"])
        var strip: [String] = []
        let gone = await files.load({ id -> Answer in
            switch id {
            case "a": .file("A")
            case "b": .later(URLError(.notConnectedToInternet))
            default: .gone
            }
        }, take: { strip = $0.map(\.id) })
        XCTAssertEqual(gone, 1)
        XCTAssertEqual(strip, ["a"])
        XCTAssertEqual(files.missing, ["b"])
        XCTAssertEqual(files.saved(landed: strip), ["a", "b"])
        XCTAssertNotNil(files.lastError)
        // Back online.
        _ = await files.load({ .file($0) }, take: { strip += $0.map(\.id) })
        XCTAssertEqual(files.missing, [])
        XCTAssertEqual(files.saved(landed: strip), ["a", "b"])
    }

    /// At no moment does the state name neither the strip's file nor the id.
    func testAFileIsTakenBeforeItStopsBeingMissing() async {
        let files = ComposerDraftFiles()
        files.expect(["a"])
        var during: [String] = []
        _ = await files.load({ .file($0) }, take: { _ in during = files.missing })
        XCTAssertEqual(during, ["a"])
    }

    func testADiscardWhileLoadingBringsNothingBack() async {
        let files = ComposerDraftFiles()
        files.expect(["a", "b"])
        var asked: [String] = []
        let gone = await files.load({ id -> Answer in
            asked.append(id)
            files.drop()
            return id == "a" ? .gone : .file(id)
        }, take: { _ in XCTFail("dropped") })
        XCTAssertEqual(gone, 0)
        XCTAssertEqual(asked, ["a"])
    }

    func testTwoLoadsAskOnce() async {
        let files = ComposerDraftFiles()
        files.expect(["a"])
        var asked = 0
        var taken = 0
        func load() -> Task<Int, Never> {
            Task { @MainActor in
                await files.load({ id -> Answer in
                    asked += 1
                    try? await Task.sleep(for: .milliseconds(20))
                    return .file(id)
                }, take: { taken += $0.count })
            }
        }
        let one = load()
        let two = load()
        _ = await (one.value, two.value)
        XCTAssertEqual(asked, 1)
        XCTAssertEqual(taken, 1)
    }

    /// The composer's own row, echoed back late, brings back nothing removed.
    func testARowBringsOnlyWhatIsNewHere() {
        let files = ComposerDraftFiles()
        files.know(["mine"])
        files.expect(["mine", "theirs"])
        XCTAssertEqual(files.missing, ["theirs"])
        // Gone elsewhere, then back (the rows were read anew).
        files.show([], landed: [])
        XCTAssertEqual(files.missing, [])
        files.show(["theirs", "strip"], landed: ["strip"])
        XCTAssertEqual(files.missing, ["theirs"])
        files.drop()
        XCTAssertFalse(files.expect(["theirs"]))
        XCTAssertEqual(files.missing, [])
    }

    func testOnlyThreeAnswersMeanGone() {
        for status in [403, 404, 410] {
            XCTAssertTrue(ComposerDraftFiles.isGone(AttachmentsError.httpError(status, "")), "\(status)")
        }
        for status in [0, 400, 401, 408, 413, 426, 429, 500, 503] {
            XCTAssertFalse(ComposerDraftFiles.isGone(AttachmentsError.httpError(status, "")), "\(status)")
        }
        XCTAssertFalse(ComposerDraftFiles.isGone(URLError(.timedOut)))
    }

    func testArrivals() {
        XCTAssertEqual(ComposerDraftFiles.arrival(edited: false, writePending: false), .show)
        XCTAssertEqual(ComposerDraftFiles.arrival(edited: true, writePending: false), .ignore)
        XCTAssertEqual(ComposerDraftFiles.arrival(edited: true, writePending: true), .adopt)
        XCTAssertEqual(ComposerDraftFiles.arrival(edited: false, writePending: true), .adopt)
    }

    func testUploadTeams() {
        let defaults = UserDefaults(suiteName: "upload-teams-test")!
        defaults.removePersistentDomain(forName: "upload-teams-test")
        for n in 0 ... 50 { UploadTeams.remember("f\(n)", teamId: "t\(n)", defaults: defaults) }
        UploadTeams.remember("f50", teamId: "t1", defaults: defaults)
        XCTAssertNil(UploadTeams.team(of: "f0", defaults: defaults))
        XCTAssertEqual(UploadTeams.team(of: "f1", defaults: defaults), "t1")
        XCTAssertEqual(UploadTeams.team(of: "f50", defaults: defaults), "t1")
        defaults.removePersistentDomain(forName: "upload-teams-test")
    }

    func testDispositionFilename() {
        XCTAssertEqual(AttachmentFiles.dispositionFilename("inline; filename=\"a b.pdf\""), "a b.pdf")
        XCTAssertEqual(
            AttachmentFiles.dispositionFilename("attachment; filename=\"M_hre.pdf\"; filename*=UTF-8''M%C3%B6hre.pdf"), "Möhre.pdf"
        )
        XCTAssertNil(AttachmentFiles.dispositionFilename("inline"))
        XCTAssertNil(AttachmentFiles.dispositionFilename(nil))
    }
}
