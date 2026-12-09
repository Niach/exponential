package com.exponential.app.data.electric

/**
 * #EXP-2555 (Danny, 2026-12-09; `fixtures/sync-indicator.json`, the TS
 * reference `packages/domain-contract/src/sync-indicator.ts`): nothing about
 * sync spins while the app is online. Offline, a retry or catch-up spins (the
 * "Syncing…" chip, the offline banner's `Retrying…`) for at most
 * [SYNC_INDICATOR_WINDOW_MS] after it started, then rests.
 */
const val SYNC_INDICATOR_WINDOW_MS = 15_000L
const val SYNC_RETRY_LABEL = "Retry"
const val SYNC_RETRYING_LABEL = "Retrying…"

data class SyncIndicator(val spinning: Boolean, val retryLabel: String)

/** [sinceMs] = ms since the retry or catch-up started, null = none started. */
fun syncIndicator(offline: Boolean, inFlight: Boolean, sinceMs: Long?): SyncIndicator {
    val spinning = offline && inFlight && sinceMs != null && sinceMs.coerceAtLeast(0L) < SYNC_INDICATOR_WINDOW_MS
    return SyncIndicator(spinning, if (spinning) SYNC_RETRYING_LABEL else SYNC_RETRY_LABEL)
}
