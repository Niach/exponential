// #PERF-33: what this process asked of the object store, per minute. The
// storage client counts every `send` (one call = all its SDK attempts) and
// every presigned URL it hands a device; the storage watch (`watch.ts`)
// reads and resets the counts once a minute. The question this answers: is a
// stalled store under OUR load (calls rise before the stall) or the
// provider's (calls flat, latency up)?

export type CallOutcome = `ok` | `timeout` | `throttled` | `error`

type Bucket = { calls: number; failed: Record<Exclude<CallOutcome, `ok`>, number>; totalMs: number; maxMs: number }

let byCommand = new Map<string, Bucket>()
let presigned = { put: 0, get: 0 }

export function outcomeOf(error: unknown): CallOutcome {
  if (!error || typeof error !== `object`) return `error`
  const { name, code, $metadata } = error as { name?: string; code?: string; $metadata?: { httpStatusCode?: number } }
  if (name === `TimeoutError` || code === `ETIMEDOUT` || code === `ECONNABORTED`) return `timeout`
  const status = $metadata?.httpStatusCode
  if (status === 503 || status === 429 || name === `SlowDown`) return `throttled`
  return `error`
}

export function recordCall(command: string, ms: number, outcome: CallOutcome): void {
  let bucket = byCommand.get(command)
  if (!bucket) {
    bucket = { calls: 0, failed: { timeout: 0, throttled: 0, error: 0 }, totalMs: 0, maxMs: 0 }
    byCommand.set(command, bucket)
  }
  bucket.calls += 1
  if (outcome !== `ok`) bucket.failed[outcome] += 1
  bucket.totalMs += ms
  bucket.maxMs = Math.max(bucket.maxMs, ms)
}

export function recordPresign(kind: `put` | `get`): void {
  presigned[kind] += 1
}

export type CallStats = {
  commands: Array<{ command: string; calls: number; avgMs: number; maxMs: number; timeout: number; throttled: number; error: number }>
  presigned: { put: number; get: number }
}

/** The counts since the last take, and a fresh start. */
export function takeCallStats(): CallStats {
  const commands = [...byCommand.entries()]
    .map(([command, b]) => ({
      command,
      calls: b.calls,
      avgMs: Math.round(b.totalMs / b.calls),
      maxMs: Math.round(b.maxMs),
      ...b.failed,
    }))
    .sort((a, b) => b.calls - a.calls || a.command.localeCompare(b.command))
  const out = { commands, presigned }
  byCommand = new Map()
  presigned = { put: 0, get: 0 }
  return out
}

/** One log fragment: `PutObject 12 avg 80 max 400 ms (2 timeout)`, … */
export function callStatsLine(stats: CallStats): string {
  const parts = stats.commands.map((c) => {
    const failed = ([`timeout`, `throttled`, `error`] as const).filter((k) => c[k] > 0).map((k) => `${c[k]} ${k}`)
    const name = c.command.replace(/Command$/, ``)
    return `${name} ${c.calls} avg ${c.avgMs} max ${c.maxMs} ms${failed.length ? ` (${failed.join(`, `)})` : ``}`
  })
  parts.push(`presigned put ${stats.presigned.put} get ${stats.presigned.get}`)
  return parts.join(`; `)
}
