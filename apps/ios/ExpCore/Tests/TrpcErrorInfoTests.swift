import Foundation
import XCTest
@testable import ExpCore

// Everything is free (EXP-2259): the only limit refusals left are a team's
// storage and the owned-teams cap. `trpcUserMessage` swaps their server
// wording for neutral copy ("Team storage is full." for storage); ordinary
// errors keep passing the server message through verbatim.
final class TrpcErrorInfoTests: XCTestCase {
    private func envelope(message: String, code: String?, batched: Bool = false) -> String {
        let codeJson = code.map { "\"data\": {\"code\": \"\($0)\"}," } ?? ""
        let error = "{\"error\": {\(codeJson) \"message\": \"\(message)\"}}"
        return batched ? "[\(error)]" : error
    }

    private static let storageMessage =
        "Your plan allows up to 500 MB of storage (attachments, session results, repositories and CI logs). The team uses 499.5 MB and this upload adds 2 MB."

    func testStorageLimitReadsAsStorageFull() {
        let error = TrpcError.httpError(412, envelope(message: Self.storageMessage, code: "PRECONDITION_FAILED"))
        XCTAssertTrue(error.isPlanLimitError)
        XCTAssertEqual(error.trpcUserMessage, storageFullNeutralMessage)
        XCTAssertEqual(error.trpcUserMessage, "Team storage is full.")
    }

    func testTeamCapIsNeutralizedInBatchedEnvelope() {
        let body = envelope(
            message: "Your plan allows up to 10 teams. Upgrade to create more.",
            code: "PRECONDITION_FAILED",
            batched: true
        )
        let error = TrpcError.httpError(412, body)
        XCTAssertTrue(error.isPlanLimitError)
        XCTAssertEqual(error.trpcUserMessage, planLimitNeutralMessage)
        XCTAssertEqual(planLimitNeutralMessage, "You've reached the limit.")
        XCTAssertFalse(error.trpcUserMessage.localizedCaseInsensitiveContains("upgrade"))
        XCTAssertFalse(error.trpcUserMessage.localizedCaseInsensitiveContains("plan"))
    }

    func testSubscriptionMessagesPassThroughVerbatim() {
        // No subscription gate is left: any such message is an ordinary one.
        let body = envelope(message: "This team has an active subscription", code: "PRECONDITION_FAILED")
        let error = TrpcError.httpError(412, body)
        XCTAssertFalse(error.isPlanLimitError)
        XCTAssertEqual(error.trpcUserMessage, "This team has an active subscription")
    }

    func testOrdinaryMessagePassesThroughVerbatim() {
        let body = envelope(message: "Board not found", code: "NOT_FOUND")
        let error = TrpcError.httpError(404, body)
        XCTAssertFalse(error.isPlanLimitError)
        XCTAssertEqual(error.trpcUserMessage, "Board not found")
    }

    func testPreconditionFailedWithoutPrefixPassesThrough() {
        // PRECONDITION_FAILED is shared with other preconditions — only the
        // "Your plan allows" prefix marks a limit.
        let body = envelope(message: "No repository linked to this board", code: "PRECONDITION_FAILED")
        let error = TrpcError.httpError(412, body)
        XCTAssertFalse(error.isPlanLimitError)
        XCTAssertEqual(error.trpcUserMessage, "No repository linked to this board")
    }

    func testPrefixWithoutPreconditionCodePassesThrough() {
        let body = envelope(message: "Your plan allows something", code: "BAD_REQUEST")
        let error = TrpcError.httpError(400, body)
        XCTAssertFalse(error.isPlanLimitError)
        XCTAssertEqual(error.trpcUserMessage, "Your plan allows something")
    }

    func testUnparsableBodyFallsBackToLocalizedDescription() {
        let error = TrpcError.httpError(500, "<html>gateway error</html>")
        XCTAssertFalse(error.isPlanLimitError)
        XCTAssertEqual(error.trpcUserMessage, error.localizedDescription)
    }

    // EXP-219: `localizedDescription` is sanitized at the source, so the many
    // surfaces that render it directly can never show a raw response body.

    func testLocalizedDescriptionShowsServerMessage() {
        let error = TrpcError.httpError(404, envelope(message: "Board not found", code: "NOT_FOUND"))
        XCTAssertEqual(error.localizedDescription, "Board not found")
    }

    func testLocalizedDescriptionNeutralizesLimitCopy() {
        let error = TrpcError.httpError(412, envelope(message: Self.storageMessage, code: "PRECONDITION_FAILED"))
        XCTAssertEqual(error.localizedDescription, storageFullNeutralMessage)
    }

    func testLocalizedDescriptionNeverEchoesUnparsableBody() {
        let error = TrpcError.httpError(502, "<html>bad gateway</html>")
        XCTAssertEqual(error.localizedDescription, "Request failed (HTTP 502)")
    }

    func testNestedJsonEnvelopeIsParsed() {
        let error = TrpcError.httpError(
            412, "{\"error\": {\"json\": {\"message\": \"No repository linked to this board\"}}}"
        )
        XCTAssertEqual(error.localizedDescription, "No repository linked to this board")
        XCTAssertEqual(error.trpcUserMessage, "No repository linked to this board")
    }

    // The tRPC `code` is the structured signal callers classify on — e.g. a
    // NOT_FOUND / FORBIDDEN is terminal instead of a reason to retry forever.

    func testErrorCodeIsExtracted() {
        let error = TrpcError.httpError(404, envelope(message: "Coding session not found", code: "NOT_FOUND"))
        XCTAssertEqual(error.trpcErrorCode, "NOT_FOUND")
    }

    func testErrorCodeIsNilForNonTrpcFailures() {
        XCTAssertNil(TrpcError.httpError(502, "<html>bad gateway</html>").trpcErrorCode)
        XCTAssertNil(NSError(domain: "test", code: 1).trpcErrorCode)
    }

    func testNonTrpcErrorFallsBackToLocalizedDescription() {
        let error = NSError(domain: "test", code: 1, userInfo: [NSLocalizedDescriptionKey: "boom"])
        XCTAssertFalse(error.isPlanLimitError)
        XCTAssertEqual(error.trpcUserMessage, "boom")
    }

    // EXP-533: a request that never reached the server must read as "you are
    // offline", not as Apple's URLError copy ("A server with the specified
    // hostname could not be found."). The sentence is byte-identical on web,
    // Android and desktop.

    private static let transportCodes: [URLError.Code] = [
        .notConnectedToInternet,
        .dnsLookupFailed,
        .cannotFindHost,
        .cannotConnectToHost,
        .networkConnectionLost,
        .timedOut,
        .internationalRoamingOff,
        .dataNotAllowed,
    ]

    func testATransportFailureSaysWhatFailed() {
        defer { NetworkReachability.isOnline = true }
        let always: Set<URLError.Code> = [.notConnectedToInternet, .internationalRoamingOff, .dataNotAllowed]
        for code in Self.transportCodes {
            let error = URLError(code)
            NetworkReachability.isOnline = true
            // #EXP-2937: a phone on Wi-Fi is not offline because a server is slow.
            let kind: TransportErrors.Kind = always.contains(code) ? .offline : code == .timedOut ? .timeout : .unreachable
            XCTAssertEqual(error.transportKind, kind, "\(code)")
            XCTAssertEqual(error.userFacingMessage, kind.copy)
            XCTAssertEqual(error.trpcUserMessage, kind.copy)
            NetworkReachability.isOnline = false
            XCTAssertEqual(error.transportKind, .offline, "\(code)")
        }
    }

    func testNonTransportUrlErrorKeepsItsDescription() {
        let error = URLError(.badServerResponse)
        XCTAssertNil(error.transportKind)
        XCTAssertEqual(error.userFacingMessage, error.localizedDescription)
    }

    func testTrpcFailureIsNeverOffline() {
        // The server answered — that proves it was reachable.
        let error = TrpcError.httpError(500, envelope(message: "Internal server error", code: "INTERNAL_SERVER_ERROR"))
        XCTAssertNil(error.transportKind)
        XCTAssertEqual(error.userFacingMessage, "Internal server error")
    }

    func testServerMessagesStillWinOverTheOfflineSentence() {
        // The 412 surfaces (limits, preconditions) are unchanged by EXP-533.
        let storage = TrpcError.httpError(412, envelope(message: Self.storageMessage, code: "PRECONDITION_FAILED"))
        XCTAssertEqual(storage.userFacingMessage, storageFullNeutralMessage)
        let precondition = TrpcError.httpError(
            412, envelope(message: "No repository linked to this board", code: "PRECONDITION_FAILED")
        )
        XCTAssertEqual(precondition.userFacingMessage, "No repository linked to this board")
    }
}
