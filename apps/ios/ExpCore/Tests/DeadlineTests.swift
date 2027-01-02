import Foundation
import XCTest
@testable import ExpCore

/// #PERF-35: push-token registration waited up to its 10 s timeout and the
/// app hung on the main thread. `Deadline.race` is the bounded wait every
/// registration step goes through.
final class DeadlineTests: XCTestCase {
    /// Nothing here measures speed: bodies block on a `Gate` until the test
    /// opens it, so a busy Mac only makes a test slower. This deadline is for
    /// races that something else must end; it outlasts a gate's patience, so a
    /// caller that is held fails on the gate.
    private static let farAway = Duration.seconds(120)

    /// The body blocks its thread until the main actor has taken a turn, asked
    /// for only once the caller is inside the race. A blocked main actor can't
    /// open the gate.
    @MainActor
    func testAMainActorCallerIsNeverBlockedWhileTheRaceWaits() async throws {
        let ranOnMain = LockedFlag()
        let mainActorTurn = Gate()
        let mainActorTurned = try await Deadline.race(Self.farAway) { () async throws -> Bool in
            if pthread_main_np() != 0 { ranOnMain.set() }
            Task { @MainActor in mainActorTurn.open() }
            return mainActorTurn.wait()
        }
        XCTAssertFalse(ranOnMain.value, "the body ran on the main thread")
        XCTAssertTrue(mainActorTurned, "the main actor was blocked while the race waited")
    }

    /// A body that ignores cancellation (blocking its thread, like a slow
    /// keychain call) doesn't hold the caller past the deadline: it stays
    /// blocked until the caller is back.
    @MainActor
    func testABlockedBodyNeverHoldsTheCallerPastTheDeadline() async {
        let callerIsBack = Gate()
        let heldTheCaller = LockedFlag()
        do {
            _ = try await Deadline.race(.milliseconds(300)) { () async throws -> Int in
                if !callerIsBack.wait() { heldTheCaller.set() }
                return 1
            }
            XCTFail("expected the deadline to win")
        } catch {
            XCTAssertTrue(error is Deadline.Expired, "\(error)")
        }
        XCTAssertFalse(heldTheCaller.value, "the caller was held past the deadline")
        callerIsBack.open()
    }

    func testTheBodyWinsBeforeTheDeadlineAndErrorsPassThrough() async throws {
        let value = try await Deadline.race(Self.farAway) { 7 }
        XCTAssertEqual(value, 7)
        struct Boom: Error {}
        do {
            _ = try await Deadline.race(Self.farAway) { () async throws -> Int in throw Boom() }
            XCTFail("expected the body's error")
        } catch {
            XCTAssertTrue(error is Boom, "\(error)")
        }
    }

    func testTheCallersCancellationEndsTheWait() async {
        let bodyStarted = expectation(description: "the body started")
        let callerIsBack = Gate()
        let heldTheCaller = LockedFlag()
        let task = Task {
            try await Deadline.race(Self.farAway) { () async throws -> Int in
                bodyStarted.fulfill()
                if !callerIsBack.wait() { heldTheCaller.set() } // ignores cancellation
                return 1
            }
        }
        await fulfillment(of: [bodyStarted], timeout: Gate.patience)
        task.cancel()
        let result = await task.result
        XCTAssertFalse(heldTheCaller.value, "the caller was held after its cancellation")
        callerIsBack.open()
        guard case .failure(let error) = result else { return XCTFail("expected a cancellation") }
        XCTAssertTrue(error is CancellationError, "\(error)")
    }
}

/// Blocks the waiting THREAD until someone opens it. It gives up after
/// `patience`, so a broken race fails its test instead of hanging the suite.
private final class Gate: Sendable {
    static let patience: TimeInterval = 30
    private let semaphore = DispatchSemaphore(value: 0)
    func open() { semaphore.signal() }
    /// False when nobody opened it in time.
    func wait() -> Bool { semaphore.wait(timeout: .now() + Self.patience) == .success }
}

private final class LockedFlag: @unchecked Sendable {
    private let lock = NSLock()
    private var flag = false
    var value: Bool { lock.withLock { flag } }
    func set() { lock.withLock { flag = true } }
}
