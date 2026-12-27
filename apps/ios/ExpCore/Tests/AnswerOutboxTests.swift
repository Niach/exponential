@testable import ExpCore
import Foundation
import XCTest

/// #EXP-2937 (transport-errors.json THE ANSWER OUTBOX): an answer is never
/// lost to a server that can't be reached.
@MainActor
final class AnswerOutboxTests: XCTestCase {
    /// The server of one test; any thread.
    private final class Server: @unchecked Sendable {
        private let lock = NSLock()
        private var _error: (any Error)?
        private var _sent: [CardAnswer] = []
        private var _card = AnswerOutbox.Card.waiting
        private var _delay = Duration.zero
        var error: (any Error)? { get { lock.withLock { _error } } set { lock.withLock { _error = newValue } } }
        var sent: [CardAnswer] { lock.withLock { _sent } }
        var card: AnswerOutbox.Card { get { lock.withLock { _card } } set { lock.withLock { _card = newValue } } }
        var delay: Duration { get { lock.withLock { _delay } } set { lock.withLock { _delay = newValue } } }
        func take(_ answer: CardAnswer) async throws {
            try await Task.sleep(for: delay)
            if let error { throw error }
            lock.withLock { _sent.append(answer) }
        }
    }

    private let server = Server()
    private var notices: [AnswerOutbox.Notice] = []
    private let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString)/answer-outbox.json")
    private let answer = CardAnswer(
        messageId: "m", answer: "Ship it", answers: .question(["Ship it"]),
        surfaceData: .object(["ok": .bool(true), "n": .number(1), "none": .null, "list": .array([.string("a")])])
    )
    private let conflict = TrpcError.httpError(409, #"{"error":{"message":"Already answered","data":{"code":"CONFLICT"}}}"#)

    override func tearDown() async throws {
        NetworkReachability.isOnline = true
        try? FileManager.default.removeItem(at: file.deletingLastPathComponent())
    }

    private func outbox() -> AnswerOutbox {
        let server = server
        let outbox = AnswerOutbox()
        outbox.configure(AnswerOutbox.Host(
            file: file,
            send: { _, answer in try await server.take(answer) },
            signedIn: { ["a"] },
            card: { _, _ in server.card },
            notice: { [weak self] in self?.notices.append($0) },
            report: { _, _ in }
        ))
        return outbox
    }

    private func settle(_ done: () -> Bool) async throws {
        for _ in 0..<200 where !done() { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(done())
    }

    func testATimedOutAnswerIsKeptAndGoesOutByItself() async throws {
        let outbox = outbox()
        server.error = URLError(.timedOut)
        let result = try await outbox.answer(accountId: "a", answer)
        XCTAssertEqual(result, .kept(.timeout), "never offline while there is a network")
        XCTAssertEqual(notices, [.kept(.timeout)])
        XCTAssertEqual(outbox.locked, ["m"])
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.path))

        server.error = nil
        outbox.kick()
        try await settle { server.sent == [answer] }
        try await settle { outbox.isEmpty }
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))
        XCTAssertEqual(outbox.locked, ["m"], "locked until its row syncs")
        XCTAssertEqual(notices.count, 1)
    }

    func testOfflineIsSaidOnlyWithoutANetwork() async throws {
        let outbox = outbox()
        server.error = URLError(.networkConnectionLost)
        NetworkReachability.isOnline = false
        let result = try await outbox.answer(accountId: "a", answer)
        XCTAssertEqual(result, .kept(.offline))
    }

    func testARestartSendsWhatAnEarlierRunLeft() async throws {
        server.error = TrpcError.httpError(502, "Bad gateway")
        let result = try await outbox().answer(accountId: "a", answer)
        XCTAssertEqual(result, .kept(.unreachable))
        server.error = nil
        let next = outbox()
        try await settle { server.sent == [answer] }
        try await settle { next.isEmpty }
    }

    func testLeavingTheScreenDoesNotCancelTheSend() async throws {
        let outbox = outbox()
        server.delay = .milliseconds(100)
        let answer = answer
        let screen = Task { _ = try await outbox.answer(accountId: "a", answer) }
        try await settle { FileManager.default.fileExists(atPath: file.path) }
        screen.cancel()
        try await settle { server.sent == [answer] }
    }

    func testARefusalIsThrownAndUnlocksTheCard() async throws {
        let outbox = outbox()
        server.error = conflict
        do {
            _ = try await outbox.answer(accountId: "a", answer)
            XCTFail("refused")
        } catch {
            XCTAssertEqual(error.userFacingMessage, "Already answered")
        }
        XCTAssertEqual(outbox.locked, [])
        XCTAssertTrue(outbox.isEmpty)
    }

    func testALostTryThatLandedIsDoneNotAnError() async throws {
        for synced in [false, true] {
            notices = []
            server.card = .waiting
            let outbox = outbox()
            server.error = URLError(.timedOut)
            _ = try await outbox.answer(accountId: "a", answer)
            server.card = synced ? .answered : .waiting
            server.error = conflict
            let empty = await outbox.flush()
            XCTAssertTrue(empty)
            XCTAssertEqual(notices, [.kept(.timeout)])
        }
    }

    func testALaterRefusalSaysSo() async throws {
        let outbox = outbox()
        server.error = URLError(.timedOut)
        _ = try await outbox.answer(accountId: "a", CardAnswer(messageId: "p", decision: .approved))
        server.error = TrpcError.httpError(403, #"{"error":{"message":"No access","data":{"code":"FORBIDDEN"}}}"#)
        let empty = await outbox.flush()
        XCTAssertTrue(empty)
        XCTAssertEqual(notices.last, .refused(verb: "answer", thing: "the plan", message: "No access"))
        XCTAssertEqual(outbox.locked, [])
    }

    func testANewerAnswerTakesTheKeptOnesPlaceAndASignedOutAccountsGo() async throws {
        let outbox = outbox()
        server.error = URLError(.timedOut)
        _ = try await outbox.answer(accountId: "a", answer)
        let newer = CardAnswer(messageId: "m", answer: "Wait")
        _ = try await outbox.answer(accountId: "a", newer)
        _ = try await outbox.answer(accountId: "gone", CardAnswer.dismiss(messageId: "other"))
        server.error = nil
        let empty = await outbox.flush()
        XCTAssertTrue(empty)
        XCTAssertEqual(server.sent, [newer])
    }
}
