import Foundation
import XCTest
@testable import ExpCore

// The upload route answers a full team storage (500 MB, EXP-2259) with HTTP 412
// whose body is the server's long limit sentence. Any surface rendering the
// error's description — the Share Extension does — gets "Team storage is
// full." instead, while the raw body stays on the case so the editor's
// storage-full classification keeps matching.
final class AttachmentsErrorTests: XCTestCase {
    private let storageCapBody = """
        {"error":"Your plan allows up to 500 MB of storage (attachments, session results, repositories and CI logs)."}
        """

    func testStorageCapDescriptionIsNeutral() {
        let error = AttachmentsError.httpError(412, storageCapBody)
        XCTAssertEqual(error.errorDescription, storageFullNeutralMessage)
        XCTAssertEqual(error.localizedDescription, storageFullNeutralMessage)
        XCTAssertEqual(storageFullNeutralMessage, "Team storage is full.")
    }

    func testStorageCapMessageIsNeutralThroughTrpcUserMessage() {
        // The Share Extension routes every submit failure through this
        // chokepoint; a non-tRPC error falls back to the neutral description.
        let error = AttachmentsError.httpError(412, storageCapBody)
        XCTAssertEqual(error.trpcUserMessage, storageFullNeutralMessage)
    }

    func testStorageCapKeepsRawBodyOnTheCase() {
        // ExpUI classifies on `.httpError(412, _)` — the body must survive.
        let error = AttachmentsError.httpError(412, storageCapBody)
        guard case let .httpError(code, body) = error else {
            return XCTFail("expected httpError")
        }
        XCTAssertEqual(code, 412)
        XCTAssertEqual(body, storageCapBody)
    }

    func testOtherStatusCodesKeepTheDiagnosticDescription() {
        let error = AttachmentsError.httpError(500, "boom")
        XCTAssertEqual(error.errorDescription, "File transfer failed: HTTP 500 boom")
    }
}
