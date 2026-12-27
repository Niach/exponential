import Foundation

/// #EXP-2937 (`fixtures/transport-errors.json`, its `$comment` is the spec):
/// what a request without an answer says, and the rules of the answer outbox
/// (`AnswerOutbox`). Mirrors: TS `transport-errors.ts`, Kotlin domain
/// `TransportErrors`.
public enum TransportErrors {
    public enum Failure: String, CaseIterable, Sendable {
        case timeout, dns, refused, dropped
    }

    public enum Kind: String, CaseIterable, Sendable {
        case offline, timeout, unreachable

        public var copy: String {
            switch self {
            case .offline: "You're offline. Check your connection and try again."
            case .timeout: "The server took too long to answer. Try again."
            case .unreachable: "Couldn't reach the server. Try again."
            }
        }

        /// The kept answer's toast (under `keptTitle`).
        public var kept: String {
            switch self {
            case .offline: "You're offline. It goes out by itself when you're back online."
            case .timeout: "The server took too long to answer. It goes out by itself."
            case .unreachable: "The server can't be reached right now. It goes out by itself."
            }
        }
    }

    /// `offline` only while the device itself has no network.
    public static func kind(_ failure: Failure, online: Bool) -> Kind {
        if !online { return .offline }
        return failure == .timeout ? .timeout : .unreachable
    }

    public static let keptTitle = "Answer saved, not sent yet"
    public static let retrySeconds = [5, 10, 20, 40, 60]
    public static let keepStatuses: Set<Int> = [502, 503, 504]

    public enum Outcome: String, Sendable {
        case done, keep, refuse
    }

    /// `status` nil = no response; `retry` = an earlier try got no answer.
    public static func outcome(status: Int?, code: String?, retry: Bool) -> Outcome {
        guard let status, !keepStatuses.contains(status) else { return .keep }
        if (200..<300).contains(status) { return .done }
        return retry && code == "CONFLICT" ? .done : .refuse
    }
}

/// Whether this device has a network at all: the app's `NetworkPathWatcher`
/// writes it, any thread reads it.
public enum NetworkReachability {
    private static let lock = NSLock()
    private nonisolated(unsafe) static var online = true

    public static var isOnline: Bool {
        get { lock.withLock { online } }
        set { lock.withLock { online = newValue } }
    }
}
