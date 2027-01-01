import Foundation
import XCTest
@testable import ExpCore

/// #EXP-3045: files upload before an issue is created, and every file that
/// stays behind is named.
@MainActor
final class UploadOutcomesTests: XCTestCase {
    private struct Refused: Error {}
    private struct NoAnswer: Error {}
    private struct Filed: Error {}
    private struct Gone: Error {}

    /// A server that refuses the named files and logs its calls.
    private final class Server {
        var refused: Set<String> = []
        var down = false
        var loseAnswer = false
        var loseRemoveAnswer = false
        var issues: [[String]] = []
        var calls: [String] = []
        private var onDraft: [String] = []

        @MainActor var steps: IssueFiling.Steps {
            IssueFiling.Steps(
                saveDraft: { _ in
                    if self.down { throw NoAnswer() }
                    if !self.issues.isEmpty { throw Filed() }
                    self.calls.append("draft")
                },
                upload: { _, id in
                    if self.down { throw NoAnswer() }
                    self.calls.append("upload \(id)")
                    if self.refused.contains(id) { throw Refused() }
                    self.onDraft.append(id)
                    return .init(id: "a-\(id)", url: "/api/attachments/a-\(id)")
                },
                remove: { id in
                    self.calls.append("remove \(id)")
                    guard self.onDraft.contains(where: { "a-\($0)" == id }) else { throw Gone() }
                    self.onDraft.removeAll { "a-\($0)" == id }
                    if self.loseRemoveAnswer { self.loseRemoveAnswer = false; throw NoAnswer() }
                },
                create: { draftId, _ in
                    if self.down { throw NoAnswer() }
                    self.calls.append("create")
                    self.issues.append(draftId == nil ? [] : self.onDraft)
                    if self.loseAnswer { self.loseAnswer = false; throw NoAnswer() }
                },
                isGone: { $0 is Gone },
                isFiled: { $0 is Filed },
                isUnanswered: { $0 is NoAnswer },
                reason: { $0 is NoAnswer ? "offline" : "refused" }
            )
        }
    }

    private func items(_ ids: String...) -> [IssueFiling.Item] {
        ids.map { .init(id: $0, name: "\($0).pdf") }
    }

    func testEveryFileIsTriedAndNoIssueWithoutOneOfThem() async throws {
        let server = Server()
        server.refused = ["b"]
        let filing = IssueFiling()
        let first = try await filing.file(items("a", "b", "c"), steps: server.steps)
        XCTAssertEqual(first, .uploadsFailed([UploadFailure(name: "b.pdf", reason: "refused")]))
        XCTAssertEqual(server.calls, ["draft", "upload a", "upload b", "upload c"])
        XCTAssertTrue(server.issues.isEmpty)
        XCTAssertTrue(filing.draftWritten)

        server.refused = []
        server.calls = []
        let second = try await filing.file(items("a", "b", "c"), steps: server.steps)
        XCTAssertEqual(second, .filed)
        XCTAssertEqual(server.calls, ["draft", "upload b", "create"])
        XCTAssertEqual(server.issues, [["a", "c", "b"]])
        XCTAssertFalse(filing.draftWritten)
    }

    func testAFailedFileCanBeRemovedAndSoCanALandedOne() async throws {
        let server = Server()
        server.refused = ["b"]
        let filing = IssueFiling()
        _ = try await filing.file(items("a", "b", "c"), steps: server.steps)
        server.calls = []
        let outcome = try await filing.file(items("c"), steps: server.steps)
        XCTAssertEqual(outcome, .filed)
        XCTAssertEqual(server.calls, ["remove a-a", "create"])
        XCTAssertEqual(server.issues, [["c"]])
    }

    func testNoNetworkCreatesNothing() async {
        let server = Server()
        server.down = true
        let filing = IssueFiling()
        do {
            _ = try await filing.file(items("a"), steps: server.steps)
            XCTFail("expected an error")
        } catch { XCTAssertTrue(error is NoAnswer) }
        XCTAssertTrue(server.issues.isEmpty)
    }

    func testALostAnswerNeverFilesASecondIssue() async throws {
        let server = Server()
        server.loseAnswer = true
        let filing = IssueFiling()
        do {
            _ = try await filing.file(items("a"), steps: server.steps)
            XCTFail("expected an error")
        } catch { XCTAssertTrue(error is NoAnswer) }
        let again = try await filing.file(items("a"), steps: server.steps)
        XCTAssertEqual(again, .filed)
        XCTAssertEqual(server.issues.count, 1)
    }

    func testAFileRemovedWithoutAnAnswerIsRemoved() async throws {
        let server = Server()
        server.refused = ["b"]
        let filing = IssueFiling()
        _ = try await filing.file(items("a", "b", "c"), steps: server.steps)
        server.loseRemoveAnswer = true
        do {
            _ = try await filing.file(items("c"), steps: server.steps)
            XCTFail("expected an error")
        } catch { XCTAssertTrue(error is NoAnswer) }
        let again = try await filing.file(items("c"), steps: server.steps)
        XCTAssertEqual(again, .filed)
        XCTAssertEqual(server.issues, [["c"]])
    }

    func testALostAnswerIsAskedForBeforeAnotherPlaceIsTried() async throws {
        let server = Server()
        let filing = IssueFiling()
        let before = try await filing.becameIssue(steps: server.steps)
        XCTAssertFalse(before)
        XCTAssertTrue(server.calls.isEmpty)
        server.loseAnswer = true
        _ = try? await filing.file(items("a"), steps: server.steps)
        server.down = true
        do {
            _ = try await filing.becameIssue(steps: server.steps)
            XCTFail("expected an error")
        } catch { XCTAssertTrue(error is NoAnswer) }
        server.down = false
        let after = try await filing.becameIssue(steps: server.steps)
        XCTAssertTrue(after)
        XCTAssertFalse(filing.draftWritten)
        XCTAssertEqual(server.issues.count, 1)
    }

    func testWithoutFilesThereIsNoDraft() async throws {
        let server = Server()
        let outcome = try await IssueFiling().file([], steps: server.steps)
        XCTAssertEqual(outcome, .filed)
        XCTAssertEqual(server.calls, ["create"])
    }

    func testAnotherPlaceUploadsAgain() async {
        let ledger = UploadLedger<String>()
        var sent: [String] = []
        for place in ["team-1", "team-1", "team-2"] {
            _ = await ledger.upload(items("a").map { .init(id: $0.id, name: $0.name) }, to: place, reason: { _ in "" }) {
                sent.append("\(place) \($0)")
                return "\(place)-\($0)"
            }
        }
        XCTAssertEqual(sent, ["team-1 a", "team-2 a"])
        XCTAssertEqual(ledger.uploaded("a", in: "team-2"), "team-2-a")
    }

    func testFailureWords() {
        let one = [UploadFailure(name: "plan.pdf", reason: "You're offline.")]
        XCTAssertEqual(UploadFailure.title(one), "Couldn't upload plan.pdf")
        XCTAssertEqual(UploadFailure.description(one), "You're offline.")
        let two = one + [UploadFailure(name: "b.png", reason: "Team storage is full.")]
        XCTAssertEqual(UploadFailure.title(two), "Couldn't upload 2 files")
        XCTAssertEqual(UploadFailure.description(two), "plan.pdf: You're offline.\nb.png: Team storage is full.")
    }

    func testRefusalWords() {
        let list = AttachmentRefusal.list(rejected: ["big.png"], images: [], files: ["x.pdf", "y.pdf"])
        XCTAssertEqual(list.map(\.title), ["Couldn't attach big.png", "Couldn't attach 2 files"])
        XCTAssertEqual(list.map(\.description), [
            ComposerAttachments.rejectedToast, "x.pdf, y.pdf: \(ComposerAttachments.fileCapToast)",
        ])
        let unnamed = AttachmentRefusal.list(rejected: [nil], images: [], files: [])
        XCTAssertEqual(unnamed.map(\.title), ["Couldn't attach the file"])
        let caps = ComposerAttachments.KindCaps(images: 1, files: 1, toast: "limit")
        let capped = AttachmentRefusal.list(rejected: [], images: [nil], files: ["x.pdf"], kindCaps: caps)
        XCTAssertEqual(capped.map(\.title), ["Couldn't attach 2 files"])
        XCTAssertEqual(capped.map(\.description), ["x.pdf: limit"])
    }

    func testTheServersSentenceReadsPlain() {
        XCTAssertEqual(AttachmentsError.httpError(413, #"{"error":"File is too large"}"#).errorDescription, "File is too large")
        XCTAssertEqual(AttachmentsError.httpError(502, "<html>bad gateway</html>").errorDescription, "File transfer failed: HTTP 502")
    }

    // MARK: - Uploads before the send

    /// A file already on its way is never sent a second time.
    func testTwoCallersUploadAFileOnce() async {
        let ledger = UploadLedger<String>()
        var sends = 0
        func upload(_ ids: [String]) -> Task<[UploadFailure], Never> {
            Task { @MainActor in
                await ledger.upload(ids.map { .init(id: $0, name: $0) }, to: "t1", reason: { "\($0)" }) { id in
                    sends += 1
                    try await Task.sleep(for: .milliseconds(20))
                    return "up-\(id)"
                }
            }
        }
        let early = upload(["a"])
        let act = upload(["a", "b"])
        let failures = await early.value + act.value
        XCTAssertEqual(failures, [])
        XCTAssertEqual(sends, 2)
        XCTAssertEqual(ledger.uploaded("a", in: "t1"), "up-a")
    }

    func testARestoredFileUploadsAgainOnlyIntoAnotherTeam() async {
        let ledger = UploadLedger<String>()
        ledger.record("old", for: "a", in: "t1")
        XCTAssertEqual(ledger.uploaded("a"), "old")
        _ = await ledger.upload([.init(id: "a", name: "a")], to: "t1", reason: { "\($0)" }) { _ in "again" }
        XCTAssertEqual(ledger.uploaded("a"), "old")
        _ = await ledger.upload([.init(id: "a", name: "a")], to: "t2", reason: { "\($0)" }) { _ in "new" }
        XCTAssertEqual(ledger.uploaded("a"), "new")
        let next = UploadLedger<String>()
        next.adopt(ledger)
        XCTAssertEqual(next.uploaded("a", in: "t1"), "old")
        XCTAssertEqual(next.uploaded("a"), "new")
    }
}
