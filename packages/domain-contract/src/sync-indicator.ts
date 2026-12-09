// #EXP-2555 (fixtures/sync-indicator.json): nothing about sync spins online;
// offline, a retry or catch-up spins for at most `windowMs`. The fixture is
// the contract; desktop, Android and iOS replay it.
import fixture from "../fixtures-runtime/sync-indicator.json" with { type: "json" }

export const SYNC_INDICATOR = fixture as { windowMs: number; copy: { retry: string; retrying: string } }

export interface SyncIndicatorInput {
  health: `online` | `offline`
  /** A retry or catch-up started and has not finished. */
  inFlight: boolean
  /** Milliseconds since it started; null = none started. */
  sinceMs: number | null
}

export function syncIndicator(input: SyncIndicatorInput): { spinning: boolean; retryLabel: string } {
  const since = input.sinceMs === null ? null : Math.max(0, input.sinceMs)
  const spinning = input.health === `offline` && input.inFlight && since !== null && since < SYNC_INDICATOR.windowMs
  return { spinning, retryLabel: spinning ? SYNC_INDICATOR.copy.retrying : SYNC_INDICATOR.copy.retry }
}
