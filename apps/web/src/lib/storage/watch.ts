// #PERF-33: the storage watch. Prod's object store stalled two nights in a
// row (2026-12-16/17, ~01:50–04:00Z: S3 request timeouts and SlowDown on
// CI log flushes, attachments, packs) with nothing on our host to show for
// it. Once a minute this PUTs and GETs one 1 KB object (`_watch/probe`,
// overwritten in place) with the short per-attempt timeout, and logs one
// line with those latencies plus what this process asked of the store that
// minute (`call-stats.ts`). The line is stdout only (central logs keep it);
// a slow or failed probe is a warning. A recurrence then has numbers: our
// own call rate against the store's latency, minute by minute.
//
// Runs with the memory watch (MEMORY_WATCH=on: one web container per host).

import { reportSchedulerRun } from "@/lib/metrics/registry"
import { memoryWatchEnabled } from "@/lib/memory-watch"
import { callStatsLine, takeCallStats, type CallStats } from "./call-stats"
import { getObject, uploadObject } from "./index"

export const STORAGE_WATCH_INTERVAL_MS = 60_000
/** A probe slower than this (either half) logs a warning. */
export const STORAGE_WATCH_SLOW_MS = 2_000
export const STORAGE_WATCH_KEY = `_watch/probe`

export type ProbeResult = { ms: number; error?: string }

export interface StorageWatchDeps {
  put: () => Promise<void>
  get: () => Promise<void>
  /** A CI-log-chunk-sized PUT (256 KB): 2026-12-18 night, the 1 KB probe
   *  stayed under 2.3 s while 256 KB log chunks timed out at 5 s, so the
   *  watch measures that size too. */
  putLarge?: () => Promise<void>
  stats: () => CallStats
  now: () => number
}

async function timed(now: () => number, op: () => Promise<void>): Promise<ProbeResult> {
  const start = now()
  try {
    await op()
    return { ms: Math.round(now() - start) }
  } catch (error) {
    const e = error as { name?: string; code?: string; message?: string }
    return { ms: Math.round(now() - start), error: e?.name || e?.code || `error` }
  }
}

const probeText = (r: ProbeResult) => `${r.ms} ms${r.error ? ` (${r.error})` : ``}`

/** One reading: the probe, then the minute's calls (the probe's own two
 *  calls land in the NEXT minute's counts). */
export async function storageWatchTick(
  deps: StorageWatchDeps
): Promise<{ line: string; slow: boolean; put: ProbeResult; get: ProbeResult; putLarge?: ProbeResult }> {
  const stats = deps.stats()
  const put = await timed(deps.now, deps.put)
  const get = put.error ? { ms: 0, error: `skipped` } : await timed(deps.now, deps.get)
  const putLarge = deps.putLarge ? await timed(deps.now, deps.putLarge) : undefined
  const failed = (r?: ProbeResult) => Boolean(r?.error && r.error !== `skipped`)
  const slowMs = (r?: ProbeResult) => (r?.ms ?? 0) >= STORAGE_WATCH_SLOW_MS
  const slow = failed(put) || failed(get) || failed(putLarge) || slowMs(put) || slowMs(get) || slowMs(putLarge)
  const large = putLarge ? `, put 256 KB ${probeText(putLarge)}` : ``
  const line = `[storage-watch] probe put ${probeText(put)}, get ${probeText(get)}${large} | last minute: ${callStatsLine(stats)}`
  return { line, slow, put, get, ...(putLarge ? { putLarge } : {}) }
}

const PROBE_BODY = new TextEncoder().encode(`x`.repeat(1024))
const PROBE_LARGE_BODY = new TextEncoder().encode(`x`.repeat(256 * 1024))

function liveDeps(): StorageWatchDeps {
  return {
    put: () => uploadObject({ key: STORAGE_WATCH_KEY, body: PROBE_BODY, contentLength: PROBE_BODY.byteLength, contentType: `text/plain`, short: true }),
    get: async () => {
      const out = await getObject(STORAGE_WATCH_KEY, { short: true })
      await out?.Body?.transformToByteArray()
    },
    putLarge: () =>
      uploadObject({ key: `${STORAGE_WATCH_KEY}-256k`, body: PROBE_LARGE_BODY, contentLength: PROBE_LARGE_BODY.byteLength, contentType: `text/plain`, short: true }),
    stats: takeCallStats,
    now: () => performance.now(),
  }
}

let started = false

export function startStorageWatch(env: Record<string, string | undefined> = process.env): void {
  if (started || !memoryWatchEnabled(env)) return
  started = true
  const deps = liveDeps()
  let running = false
  const run = async () => {
    if (running) return
    running = true
    const start = performance.now()
    try {
      const { line, slow, put, get } = await storageWatchTick(deps)
      if (slow) console.warn(line)
      else console.log(line)
      reportSchedulerRun(`storage-watch`, { ok: !slow, durationMs: performance.now() - start, detail: `put ${probeText(put)}, get ${probeText(get)}` })
    } catch (err) {
      reportSchedulerRun(`storage-watch`, { ok: false, durationMs: performance.now() - start, error: String(err) })
    } finally {
      running = false
    }
  }
  setInterval(() => void run(), STORAGE_WATCH_INTERVAL_MS)
}
