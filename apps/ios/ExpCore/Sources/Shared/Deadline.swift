import Foundation

/// #EXP-1623 / #PERF-35: a RACE against a deadline, not a task group: a group
/// waits for every child, so a body that ignores cancellation (the uniffi
/// `send_chat` future while iroh dials, a keychain or relay call) held the
/// caller far past its deadline. The body runs DETACHED (never on the
/// caller's actor, so a main-actor caller is never blocked by it); the loser
/// is cancelled and never awaited.
public enum Deadline {
    public struct Expired: Error {
        public init() {}
    }

    public static func race<T: Sendable>(
        _ timeout: Duration,
        timeoutError: any Error = Expired(),
        _ body: @escaping @Sendable () async throws -> T
    ) async throws -> T {
        let race = DeadlineRace<T>()
        let priority = Task.currentPriority
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                race.start(
                    continuation,
                    work: Task.detached(priority: priority) { try await body() },
                    timeout: timeout,
                    timeoutError: timeoutError
                )
            }
        } onCancel: {
            race.finish(.failure(CancellationError()))
        }
    }
}

/// `Deadline.race`'s one-shot finish line: the work, the clock or the
/// caller's cancellation, whichever comes first, resumes the caller.
private final class DeadlineRace<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<T, Error>?
    private var work: Task<T, Error>?
    private var clock: Task<Void, Never>?
    private var outcome: Result<T, Error>?

    func start(
        _ continuation: CheckedContinuation<T, Error>,
        work: Task<T, Error>,
        timeout: Duration,
        timeoutError: any Error
    ) {
        let early = lock.withLock { () -> Result<T, Error>? in
            self.continuation = continuation
            self.work = work
            return outcome
        }
        if let early {
            work.cancel()
            lock.withLock { self.continuation = nil }
            continuation.resume(with: early)
            return
        }
        let clock = Task.detached { [weak self] in
            try? await Task.sleep(for: timeout)
            guard !Task.isCancelled else { return }
            self?.finish(.failure(timeoutError))
        }
        lock.withLock { self.clock = clock }
        Task.detached { [weak self] in
            let result = await work.result
            self?.finish(result)
        }
    }

    func finish(_ result: Result<T, Error>) {
        let (continuation, work, clock) = lock.withLock { () -> (CheckedContinuation<T, Error>?, Task<T, Error>?, Task<Void, Never>?) in
            guard case .none = outcome else { return (nil, nil, nil) }
            outcome = result
            defer { self.continuation = nil }
            return (self.continuation, self.work, self.clock)
        }
        work?.cancel()
        clock?.cancel()
        continuation?.resume(with: result)
    }
}
