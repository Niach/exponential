// #PERF-33: what this process asked of the object store, per minute. The
// storage client counts every `send` (one call = all its SDK attempts) and
// every presigned URL it hands a device; the storage watch (`watch.ts`)
// reads and resets the counts once a minute. The question this answers: is a
// stalled store under OUR load (calls rise before the stall) or the
// provider's (calls flat, latency up)?
//
// The counts live on globalThis: the server bundle carries more than one copy
// of the storage module (2026-12-18: 199 CI log flushes timed out in the
// watch's own process, none in its counts), and every copy must feed the one
// the watch reads.

export type CallOutcome = `ok` | `timeout` | `throttled` | `error`

type Bucket = { calls: number; failed: Record<Exclude<CallOutcome, `ok`>, number>; totalMs: number; maxMs: number; bytes: number }
type State = { byCommand: Map<string, Bucket>; presigned: { put: number; get: number } }

const STATE_KEY = `__expStorageCallStats`
function state(): State {
  const g = globalThis as unknown as Record<string, State | undefined>
  return (g[STATE_KEY] ??= { byCommand: new Map(), presigned: { put: 0, get: 0 } })
}

export function outcomeOf(error: unknown): CallOutcome {
  if (!error || typeof error !== `object`) return `error`
  const { name, code, $metadata } = error as { name?: string; code?: string; $metadata?: { httpStatusCode?: number } }
  if (name === `TimeoutError` || code === `ETIMEDOUT` || code === `ECONNABORTED`) return `timeout`
  const status = $metadata?.httpStatusCode
  if (status === 503 || status === 429 || name === `SlowDown`) return `throttled`
  return `error`
}

/** #PERF-33: the store answered too late or told us to slow down. It passes by
 *  itself; work that is retried later logs it at info level, no alert. */
export function isStorageStall(error: unknown): boolean {
  if ((error as { name?: string } | null)?.name === `StorageThrottledError`) return true
  const outcome = outcomeOf(error)
  return outcome === `timeout` || outcome === `throttled`
}

/** `bytes` = the request body sent (a PutObject's ContentLength), 0 if none. */
export function recordCall(command: string, ms: number, outcome: CallOutcome, bytes = 0): void {
  const { byCommand } = state()
  let bucket = byCommand.get(command)
  if (!bucket) {
    bucket = { calls: 0, failed: { timeout: 0, throttled: 0, error: 0 }, totalMs: 0, maxMs: 0, bytes: 0 }
    byCommand.set(command, bucket)
  }
  bucket.bytes += bytes
  bucket.calls += 1
  if (outcome !== `ok`) bucket.failed[outcome] += 1
  bucket.totalMs += ms
  bucket.maxMs = Math.max(bucket.maxMs, ms)
}

export function recordPresign(kind: `put` | `get`): void {
  state().presigned[kind] += 1
}

export type CallStats = {
  commands: Array<{ command: string; calls: number; avgMs: number; maxMs: number; bytes: number; timeout: number; throttled: number; error: number }>
  presigned: { put: number; get: number }
}

/** The counts since the last take, and a fresh start. */
export function takeCallStats(): CallStats {
  const st = state()
  const commands = [...st.byCommand.entries()]
    .map(([command, b]) => ({
      command,
      calls: b.calls,
      avgMs: Math.round(b.totalMs / b.calls),
      maxMs: Math.round(b.maxMs),
      bytes: b.bytes,
      ...b.failed,
    }))
    .sort((a, b) => b.calls - a.calls || a.command.localeCompare(b.command))
  const out = { commands, presigned: st.presigned }
  st.byCommand = new Map()
  st.presigned = { put: 0, get: 0 }
  return out
}

/** One log fragment: `PutObject 12 avg 80 max 400 ms (2 timeout)`, … */
export function callStatsLine(stats: CallStats): string {
  const parts = stats.commands.map((c) => {
    const failed = ([`timeout`, `throttled`, `error`] as const).filter((k) => c[k] > 0).map((k) => `${c[k]} ${k}`)
    const name = c.command.replace(/Command$/, ``)
    const kb = c.bytes > 0 ? ` ${Math.round(c.bytes / 1024)} KB` : ``
    return `${name} ${c.calls}${kb} avg ${c.avgMs} max ${c.maxMs} ms${failed.length ? ` (${failed.join(`, `)})` : ``}`
  })
  parts.push(`presigned put ${stats.presigned.put} get ${stats.presigned.get}`)
  return parts.join(`; `)
}
