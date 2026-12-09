import Foundation

/// #EXP-2555 (Danny, 2026-12-09; `fixtures/sync-indicator.json`, the TS
/// reference `packages/domain-contract/src/sync-indicator.ts`): nothing about
/// sync spins while the app is online; offline, a retry or catch-up spins for
/// at most `windowMs` after it started. iOS's offline banner has no Retry and
/// nothing spins, so it already follows the rule; this mirror replays the
/// fixture so a future indicator does too.
public enum SyncIndicator {
    public static let windowMs: Int64 = 15_000
    public static let retryLabel = "Retry"
    public static let retryingLabel = "Retrying…"

    /// `sinceMs` = ms since the retry or catch-up started, nil = none started.
    public static func state(offline: Bool, inFlight: Bool, sinceMs: Int64?) -> (spinning: Bool, retryLabel: String) {
        let spinning = offline && inFlight && sinceMs.map { max(0, $0) < windowMs } == true
        return (spinning, spinning ? retryingLabel : retryLabel)
    }
}
