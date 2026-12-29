// #EXP-1617: CI logs live in the bucket as chunk objects
// (`ci-logs/<team>/<job>/<seq>`), appended by the runner (already redacted
// on the device) and read on demand: the run page fetches from an offset
// and tails while the job runs. Never synced. `ci_jobs.log_bytes` counts
// toward the team's storage; `log_chunks` (server-only) holds each chunk's
// byte length so a read finds its first chunk without listing the bucket.
//
// #PERF-33: an append never waits on the bucket. It writes the chunk to the
// server-only `ci_log_tail` (one row, in the same transaction that grows
// `log_chunks`) and kicks a background flush that uploads each tail row as
// its chunk object and only THEN deletes the row; the watchdog flushes what
// a crash or a failed upload left behind. A read takes each chunk from the
// tail first, else from the bucket, so it sees the same bytes either way
// (an object exists before its row goes). The bucket layout is unchanged:
// old jobs, re-runs' reused logs and the orphan sweep read as before.

import { and, asc, eq, gte, inArray, lt, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciJobs, ciLogTail, teams, type CiJob } from "@/db/schema"
import { assertWithinStorageLimit } from "@/lib/billing"
import { deleteObject, getObject, listKeys, listPrefixes, uploadObject } from "@/lib/storage"
import { isStorageStall } from "@/lib/storage/call-stats"

/** One chunk at most (the runner flushes about every second). */
export const CI_LOG_CHUNK_MAX = 256 * 1024
/** One job's log at most; beyond it the runner's appends are dropped. */
export const CI_LOG_JOB_MAX = 64 * 1024 * 1024
/** One read returns at most this much (the client reads again). */
export const CI_LOG_READ_MAX = 512 * 1024
/** Tail rows one flush pass loads at once (each at most CI_LOG_CHUNK_MAX). */
const FLUSH_BATCH = 16
/** The watchdog flushes tail rows older than this (a lost or failed flush). */
export const CI_LOG_TAIL_STALE_MS = 60_000
/** #PERF-33: a tail row this old is an error. The bucket's nightly stalls last
 *  up to ~5 h and heal by themselves; the rows are safe in the database. */
export const CI_LOG_TAIL_STUCK_MS = 6 * 60 * 60_000
/** The stuck error is logged at most this often. */
const STUCK_REPORT_MS = 60 * 60_000
/** Past every seq (`ci_log_tail.seq` is an int4). */
const SEQ_END = 2_147_483_647

export function chunkKey(logKey: string, seq: number): string {
  return `${logKey}/${String(seq).padStart(6, `0`)}`
}

export type AppendResult = { ok: true; next: number } | { ok: false; reason: `seq` | `full` | `storage` | `not_running` }

/** The database half of the log (`ci_jobs.log_chunks` + `ci_log_tail`);
 *  tests swap in an in-memory one (`setLogStoreForTests`). */
export interface LogStore {
  /** Grows the job's chunk index by `body` at `seq` and keeps `body` in the
   *  tail, atomically; false = the job no longer runs or its log is not at
   *  `seq` (a concurrent append won). */
  append(args: { jobId: string; logKey: string; seq: number; body: Uint8Array }): Promise<boolean>
  jobLog(jobId: string): Promise<{ status: string; logChunks: number[] } | null>
  /** Tail rows of a log in seq order, `from` ≤ seq < `to`, at most `limit`. */
  tail(logKey: string, from: number, to: number, limit: number): Promise<Array<{ seq: number; body: Uint8Array }>>
  /** Drops a tail row if it still holds `body`. */
  dropTail(logKey: string, seq: number, body: Uint8Array): Promise<void>
  /** Logs with a tail row written before `before`. */
  staleLogs(before: Date, limit: number): Promise<string[]>
}

const dbStore: LogStore = {
  async append({ jobId, logKey, seq, body }) {
    return db.transaction(async (tx) => {
      // The row lock orders concurrent appends of one job: the loser of a
      // same-seq race finds the length moved and writes nothing.
      const [moved] = await tx
        .update(ciJobs)
        .set({
          logChunks: sql`${ciJobs.logChunks} || ${JSON.stringify([body.byteLength])}::jsonb`,
          logBytes: sql`${ciJobs.logBytes} + ${body.byteLength}`,
        })
        .where(and(eq(ciJobs.id, jobId), eq(ciJobs.status, `in_progress`), sql`jsonb_array_length(${ciJobs.logChunks}) = ${seq}`))
        .returning({ id: ciJobs.id })
      if (!moved) return false
      // A re-queued job's second attempt reuses its log key: its chunks
      // replace the first attempt's.
      const bytes = Buffer.from(body)
      await tx
        .insert(ciLogTail)
        .values({ logKey, seq, jobId, body: bytes })
        .onConflictDoUpdate({ target: [ciLogTail.logKey, ciLogTail.seq], set: { jobId, body: bytes, createdAt: sql`now()` } })
      return true
    })
  },
  async jobLog(jobId) {
    const [row] = await db.select({ status: ciJobs.status, logChunks: ciJobs.logChunks }).from(ciJobs).where(eq(ciJobs.id, jobId)).limit(1)
    return row ?? null
  },
  async tail(logKey, from, to, limit) {
    const rows = await db
      .select({ seq: ciLogTail.seq, body: ciLogTail.body })
      .from(ciLogTail)
      .where(and(eq(ciLogTail.logKey, logKey), gte(ciLogTail.seq, from), lt(ciLogTail.seq, to)))
      .orderBy(asc(ciLogTail.seq))
      .limit(limit)
    return rows.map((row) => ({ seq: row.seq, body: new Uint8Array(row.body) }))
  },
  async dropTail(logKey, seq, body) {
    await db
      .delete(ciLogTail)
      .where(and(eq(ciLogTail.logKey, logKey), eq(ciLogTail.seq, seq), sql`${ciLogTail.body} = ${Buffer.from(body)}`))
  },
  async staleLogs(before, limit) {
    const rows = await db.selectDistinct({ logKey: ciLogTail.logKey }).from(ciLogTail).where(lt(ciLogTail.createdAt, before)).limit(limit)
    return rows.map((row) => row.logKey)
  },
}

let store: LogStore = dbStore
export function setLogStoreForTests(next: LogStore | null): void {
  store = next ?? dbStore
}

/** Append chunk `seq` (0-based; a repeat of a stored seq is a no-op). One
 *  transaction, no object-storage call: the bucket gets it in the background. */
export async function appendLog(job: CiJob, seq: number, text: string): Promise<AppendResult> {
  if (job.status !== `in_progress` || !job.logKey) return { ok: false, reason: `not_running` }
  const logKey = job.logKey
  const chunks = job.logChunks
  if (seq < chunks.length) return { ok: true, next: chunks.length }
  if (seq !== chunks.length) return { ok: false, reason: `seq` }
  const body = new TextEncoder().encode(text)
  if (body.byteLength === 0) return { ok: true, next: chunks.length }
  if (body.byteLength > CI_LOG_CHUNK_MAX) return { ok: false, reason: `full` }
  if (job.logBytes + body.byteLength > CI_LOG_JOB_MAX) return { ok: false, reason: `full` }
  try {
    await assertWithinStorageLimit(job.teamId, body.byteLength)
  } catch {
    return { ok: false, reason: `storage` }
  }
  const stored = await store.append({ jobId: job.id, logKey, seq, body })
  if (stored) {
    kickFlush(logKey)
    return { ok: true, next: seq + 1 }
  }
  const now = await store.jobLog(job.id)
  if (now && now.logChunks.length > seq) return { ok: true, next: now.logChunks.length }
  if (!now || now.status !== `in_progress`) return { ok: false, reason: `not_running` }
  return { ok: false, reason: `seq` }
}

const flushes = new Map<string, { again: boolean; done: Promise<number> }>()

/** Uploads a log's tail rows as chunk objects, oldest first, deleting each
 *  row once its object is stored. One flush per log at a time in this
 *  process (a call during one makes it pass again). Returns the chunks
 *  uploaded; an upload failure stops the pass (the rows stay, the watchdog
 *  retries). */
export function flushLogTail(logKey: string): Promise<number> {
  const running = flushes.get(logKey)
  if (running) {
    running.again = true
    return running.done
  }
  const entry = { again: false, done: Promise.resolve(0) }
  flushes.set(logKey, entry)
  entry.done = (async () => {
    let uploaded = 0
    try {
      do {
        entry.again = false
        uploaded += await flushPass(logKey)
      } while (entry.again)
    } finally {
      flushes.delete(logKey)
    }
    return uploaded
  })()
  return entry.done
}

async function flushPass(logKey: string): Promise<number> {
  let uploaded = 0
  for (;;) {
    const rows = await store.tail(logKey, 0, SEQ_END, FLUSH_BATCH)
    if (rows.length === 0) return uploaded
    for (const row of rows) {
      await uploadObject({ body: row.body, contentLength: row.body.byteLength, contentType: `text/plain; charset=utf-8`, key: chunkKey(logKey, row.seq), short: true })
      // Only the bytes just stored: a re-queued attempt may have replaced them.
      await store.dropTail(logKey, row.seq, row.body)
      uploaded++
    }
  }
}

/** A failed flush loses nothing (the rows stay). A stalled bucket is one
 *  info line; anything else a warning. */
function logFlushFailure(logKey: string, err: unknown): void {
  if (isStorageStall(err)) console.log(`[ci] log flush of ${logKey} waits for a slow bucket; the watchdog retries`)
  else console.warn(`[ci] log flush of ${logKey} failed; the watchdog retries`, err)
}

function kickFlush(logKey: string): void {
  void flushLogTail(logKey).catch((err) => logFlushFailure(logKey, err))
}

/** The job ended: its last chunks go to the bucket now (not awaited). */
export function flushJobLog(logKey: string | null): void {
  if (logKey) kickFlush(logKey)
}

let lastStuckReport = -Infinity

/** The watchdog's pass: flushes every log with a tail row older than
 *  CI_LOG_TAIL_STALE_MS (a crash, a restart or a failed upload). Rows it
 *  still could not move after CI_LOG_TAIL_STUCK_MS are the one error. */
export async function flushStaleLogTails(now: Date = new Date()): Promise<number> {
  const before = new Date(now.getTime() - CI_LOG_TAIL_STALE_MS)
  let uploaded = 0
  for (const logKey of await store.staleLogs(before, 50)) {
    uploaded += await flushLogTail(logKey).catch((err) => {
      logFlushFailure(logKey, err)
      return 0
    })
  }
  if (now.getTime() - lastStuckReport >= STUCK_REPORT_MS) {
    const stuck = await store.staleLogs(new Date(now.getTime() - CI_LOG_TAIL_STUCK_MS), 50)
    if (stuck.length > 0) {
      lastStuckReport = now.getTime()
      console.error(`[ci] ${stuck.length} CI log(s) not in the bucket after ${CI_LOG_TAIL_STUCK_MS / 3_600_000} h: ${stuck.slice(0, 5).join(`, `)}`)
    }
  }
  return uploaded
}

export interface LogRead {
  /** Text from `offset` (whole chunks after the first). */
  text: string
  nextOffset: number
  /** The job finished and this is the end of its log. */
  complete: boolean
}

/** The log from byte `offset`, at most CI_LOG_READ_MAX. */
export async function readLog(job: CiJob, offset: number): Promise<LogRead> {
  const complete = job.status === `completed`
  if (!job.logKey) return { text: ``, nextOffset: 0, complete }
  const logKey = job.logKey
  const sizes = job.logChunks
  let start = 0
  let first = 0
  while (first < sizes.length && start + sizes[first] <= offset) {
    start += sizes[first]
    first++
  }
  // The chunks this read covers, then the ones still in the tail.
  let end = first
  let planned = 0
  let at = start
  while (end < sizes.length && planned < CI_LOG_READ_MAX) {
    planned += sizes[end] - Math.max(0, offset - at)
    at += sizes[end]
    end++
  }
  const tail = new Map<number, Uint8Array>()
  if (end > first) {
    for (const row of await store.tail(logKey, first, end, end - first)) tail.set(row.seq, row.body)
  }
  const parts: Uint8Array[] = []
  let read = 0
  let cursor = start
  for (let seq = first; seq < end; seq++) {
    let bytes = tail.get(seq)
    if (!bytes) {
      const object = await getObject(chunkKey(logKey, seq), { short: true })
      bytes = object?.Body ? await object.Body.transformToByteArray() : new Uint8Array(sizes[seq])
    }
    const skip = Math.max(0, offset - cursor)
    const slice = bytes.subarray(skip)
    parts.push(slice)
    read += slice.byteLength
    cursor += sizes[seq]
  }
  const merged = new Uint8Array(read)
  let put = 0
  for (const part of parts) {
    merged.set(part, put)
    put += part.byteLength
  }
  const nextOffset = Math.max(offset, cursor)
  return {
    text: new TextDecoder().decode(merged),
    nextOffset,
    complete: complete && end >= sizes.length,
  }
}

/** #FEED-407 (emcp pr-get.json): a log's last `bytes` (at most
 *  CI_LOG_READ_MAX), starting at a whole line: a cut first line (perhaps
 *  mid-character) is dropped. Reads only the chunks it covers. */
export async function readLogTail(job: CiJob, bytes: number): Promise<string> {
  const total = job.logChunks.reduce((sum, size) => sum + size, 0)
  // One byte early: a log cut right after a newline keeps its first line.
  const offset = Math.max(0, total - Math.min(bytes, CI_LOG_READ_MAX - 1) - 1)
  const { text } = await readLog(job, offset)
  if (offset === 0) return text
  const newline = text.indexOf(`\n`)
  return newline === -1 ? `` : text.slice(newline + 1)
}

const LOG_ROOT = `ci-logs/`
const UUID = /^[0-9a-f-]{36}$/i
/** The orphan sweep runs at most this often (the watchdog ticks every minute). */
export const CI_LOG_SWEEP_MS = 60 * 60_000
let lastSweep = 0

async function deletePrefix(prefix: string): Promise<number> {
  let deleted = 0
  for (let page = 0; page < 50; page++) {
    const keys = await listKeys(prefix)
    if (keys.length === 0) break
    for (const key of keys) await deleteObject(key).catch(() => {})
    deleted += keys.length
  }
  return deleted
}

/** Log chunks whose team or job is gone (a team, repo or run deleted: the
 *  cascade never touches the bucket). Hourly; returns the objects deleted. */
export async function sweepOrphanLogs(now: Date = new Date()): Promise<number> {
  if (now.getTime() - lastSweep < CI_LOG_SWEEP_MS) return 0
  lastSweep = now.getTime()
  let deleted = 0
  const teamPrefixes = (await listPrefixes(LOG_ROOT)).filter((p) => UUID.test(p.slice(LOG_ROOT.length, -1)))
  if (teamPrefixes.length === 0) return 0
  const teamIds = teamPrefixes.map((p) => p.slice(LOG_ROOT.length, -1))
  const live = new Set((await db.select({ id: teams.id }).from(teams).where(inArray(teams.id, teamIds))).map((t) => t.id))
  for (const prefix of teamPrefixes) {
    const teamId = prefix.slice(LOG_ROOT.length, -1)
    if (!live.has(teamId)) {
      deleted += await deletePrefix(prefix)
      continue
    }
    const jobPrefixes = (await listPrefixes(prefix)).filter((p) => UUID.test(p.slice(prefix.length, -1)))
    if (jobPrefixes.length === 0) continue
    // A re-run's reused job points at the old job's chunks: still in use.
    const used = new Set(
      (await db.select({ logKey: ciJobs.logKey }).from(ciJobs).where(inArray(ciJobs.logKey, jobPrefixes.map((p) => p.slice(0, -1)))))
        .map((row) => row.logKey)
    )
    for (const jobPrefix of jobPrefixes) {
      if (!used.has(jobPrefix.slice(0, -1))) deleted += await deletePrefix(jobPrefix)
    }
  }
  return deleted
}
