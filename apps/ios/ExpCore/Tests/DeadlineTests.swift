import Foundation
import XCTest
@testable import ExpCore

/// #PERF-35: push-token registration waited up to its 10 s timeout and the
/// app hung on the main thread. `Deadline.race` is the bounded wait every
/// registration step goes through.
final class DeadlineTests: XCTestCase {
    /// A body that ignores cancellation (blocking its thread, like a slow
    /// keychain call) neither holds the caller past the deadline nor runs on
    /// the main actor, and the main actor keeps turning while the caller waits.
    @MainActor
    func testAMainActorCallerIsNeverBlockedWhileTheRaceWaits() async {
        let ranOnMain = LockedFlag()
        var ticks = 0
        let ticker = Task { @MainActor in
            while !Task.isCancelled {
                ticks += 1
                try? await Task.sleep(for: .milliseconds(10))
            }
        }
        let started = ContinuousClock.now
        do {
            _ = try await Deadline.race(.milliseconds(300)) { () async throws -> Int in
                if pthread_main_np() != 0 { ranOnMain.set() }
                usleep(2_000_000) // blocks its thread, ignoring cancellation
                return 1
            }
            XCTFail("expected the deadline to win")
        } catch {
            XCTAssertTrue(error is Deadline.Expired, "\(error)")
        }
        let waited = ContinuousClock.now - started
        ticker.cancel()
        XCTAssertFalse(ranOnMain.value, "the body ran on the main thread")
        XCTAssertLessThan(waited, .seconds(1), "the caller was held past the deadline")
        // ~30 ticks in 300 ms when the main actor is free; none when blocked.
        XCTAssertGreaterThan(ticks, 5, "the main actor was blocked while the race waited")
    }

    func testTheBodyWinsBeforeTheDeadlineAndErrorsPassThrough() async throws {
        let value = try await Deadline.race(.seconds(2)) { 7 }
        XCTAssertEqual(value, 7)
        struct Boom: Error {}
        do {
            _ = try await Deadline.race(.seconds(2)) { () async throws -> Int in throw Boom() }
            XCTFail("expected the body's error")
        } catch {
            XCTAssertTrue(error is Boom, "\(error)")
        }
    }

    func testTheCallersCancellationEndsTheWait() async {
        let task = Task {
            try await Deadline.race(.seconds(5)) { () async throws -> Int in
                usleep(2_000_000) // blocks its thread, ignoring cancellation
                return 1
            }
        }
        try? await Task.sleep(for: .milliseconds(50))
        let started = ContinuousClock.now
        task.cancel()
        let result = await task.result
        XCTAssertLessThan(ContinuousClock.now - started, .seconds(1))
        guard case .failure(let error) = result else { return XCTFail("expected a cancellation") }
        XCTAssertTrue(error is CancellationError, "\(error)")
    }
}

private final class LockedFlag: @unchecked Sendable {
    private let lock = NSLock()
    private var flag = false
    var value: Bool { lock.withLock { flag } }
    func set() { lock.withLock { flag = true } }
}
