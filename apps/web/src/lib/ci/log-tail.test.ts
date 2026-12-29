import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import type { CiJob } from "@/db/schema"

// #PERF-33: an append writes the chunk to the database tail and returns; a
// background flush moves it to the bucket. The bucket here is an in-memory
// map behind a faked `@/lib/storage` whose PUT can be made to hang (the
// ~54 s Hetzner PUTs); the database half is an in-memory LogStore.

const bucket = new Map<string, Uint8Array>()
let putGate: Promise<void> | null = null
let putFails = false
let putError: Error | null = null
const puts: string[] = []
vi.mock(`@/lib/storage`, () => ({
  uploadObject: vi.fn(async ({ key, body }: { key: string; body: Uint8Array }) => {
    puts.push(key)
    if (putGate) await putGate
    if (putFails) throw putError ?? new Error(`GatewayTimeout`)
    bucket.set(key, new Uint8Array(body))
  }),
  getObject: vi.fn(async (key: string) => {
    const bytes = bucket.get(key)
    return bytes ? { Body: { transformToByteArray: async () => bytes } } : null
  }),
  deleteObject: vi.fn(),
  listKeys: vi.fn(async () => []),
  listPrefixes: vi.fn(async () => []),
}))
vi.mock(`@/lib/billing`, () => ({ assertWithinStorageLimit: vi.fn() }))
vi.mock(`@/db/connection`, () => ({ db: {} }))

const logs = await import(`@/lib/ci/logs`)
const { appendLog, readLog, readLogTail, flushLogTail, flushJobLog, flushStaleLogTails, chunkKey, setLogStoreForTests, CI_LOG_READ_MAX, CI_LOG_TAIL_STALE_MS, CI_LOG_TAIL_STUCK_MS } = logs

// A fresh key per test: a flush left hanging on a never-answering PUT
// holds its key's slot for the rest of the file.
let LOG_KEY = ``
let keys = 0
const JOB_ID = `33333333-3333-4333-8333-333333333333`

/** The database: the job row and the tail, each call one atomic step. */
function memoryStore() {
  const job = { status: `in_progress`, logChunks: [] as number[], logBytes: 0 }
  const tail = new Map<number, { body: Uint8Array; at: number }>()
  let clock = 0
  const store: import("@/lib/ci/logs").LogStore = {
    async append({ seq, body }) {
      await Promise.resolve()
      if (job.status !== `in_progress` || job.logChunks.length !== seq) return false
      job.logChunks.push(body.byteLength)
      job.logBytes += body.byteLength
      tail.set(seq, { body, at: clock })
      return true
    },
    async jobLog() {
      return { status: job.status, logChunks: [...job.logChunks] }
    },
    async tail(_logKey, from, to, limit) {
      return [...tail.entries()]
        .filter(([seq]) => seq >= from && seq < to)
        .sort(([a], [b]) => a - b)
        .slice(0, limit)
        .map(([seq, row]) => ({ seq, body: row.body }))
    },
    async dropTail(_logKey, seq, body) {
      if (tail.get(seq)?.body === body) tail.delete(seq)
    },
    async staleLogs(before, limit) {
      return [...tail.values()].some((row) => row.at < before.getTime()) ? [LOG_KEY].slice(0, limit) : []
    },
  }
  return { store, job, tail, tick: (ms: number) => (clock += ms) }
}

let db: ReturnType<typeof memoryStore>
const jobRow = (): CiJob =>
  ({ id: JOB_ID, teamId: `t`, status: db.job.status, logKey: LOG_KEY, logChunks: [...db.job.logChunks], logBytes: db.job.logBytes }) as unknown as CiJob

/** Lets the background flush run to the end. */
const settle = async () => {
  for (let i = 0; i < 50; i++) await new Promise((resolve) => setTimeout(resolve, 0))
}

beforeEach(() => {
  LOG_KEY = `ci-logs/11111111-1111-4111-8111-111111111111/${JOB_ID}-${keys++}`
  bucket.clear()
  puts.length = 0
  putGate = null
  putFails = false
  db = memoryStore()
  setLogStoreForTests(db.store)
})
afterEach(() => setLogStoreForTests(null))

describe(`readLogTail (#FEED-407)`, () => {
  it(`reads only the end, from a whole line`, async () => {
    expect(await appendLog(jobRow(), 0, `alpha\nbeta\n`)).toEqual({ ok: true, next: 1 })
    expect(await appendLog(jobRow(), 1, `gamma\ndelta\n`)).toEqual({ ok: true, next: 2 })
    db.job.status = `completed`
    // 8 bytes from the end start inside "gamma": the cut line goes.
    expect(await readLogTail(jobRow(), 8)).toBe(`delta\n`)
    // A cut right after a newline keeps the whole first line.
    expect(await readLogTail(jobRow(), 12)).toBe(`gamma\ndelta\n`)
    // More than the log: all of it.
    expect(await readLogTail(jobRow(), 1024)).toBe(`alpha\nbeta\ngamma\ndelta\n`)
  })
})

describe(`appendLog + readLog (tail)`, () => {
  it(`reads the chunks in append order from the tail, the bucket, and both mixed`, async () => {
    putGate = new Promise(() => {}) // the bucket never answers
    expect(await appendLog(jobRow(), 0, `one\n`)).toEqual({ ok: true, next: 1 })
    expect(await appendLog(jobRow(), 1, `two\n`)).toEqual({ ok: true, next: 2 })
    expect(await appendLog(jobRow(), 2, `three\n`)).toEqual({ ok: true, next: 3 })
    // Nothing reached the bucket: the whole log comes from the tail.
    expect(bucket.size).toBe(0)
    expect(await readLog(jobRow(), 0)).toEqual({ text: `one\ntwo\nthree\n`, nextOffset: 14, complete: false })
    // From an offset inside a chunk.
    expect(await readLog(jobRow(), 5)).toEqual({ text: `wo\nthree\n`, nextOffset: 14, complete: false })
    // Chunk 0 flushed, 1 and 2 still in the tail: the same bytes.
    bucket.set(chunkKey(LOG_KEY, 0), new TextEncoder().encode(`one\n`))
    db.tail.delete(0)
    expect((await readLog(jobRow(), 0)).text).toBe(`one\ntwo\nthree\n`)
  })

  it(`an old job's log (bucket only, no tail rows) reads as before`, async () => {
    db.job.status = `completed`
    db.job.logChunks = [3, 3]
    bucket.set(chunkKey(LOG_KEY, 0), new TextEncoder().encode(`ab\n`))
    bucket.set(chunkKey(LOG_KEY, 1), new TextEncoder().encode(`cd\n`))
    expect(await readLog(jobRow(), 0)).toEqual({ text: `ab\ncd\n`, nextOffset: 6, complete: true })
    expect(await readLog(jobRow(), 6)).toEqual({ text: ``, nextOffset: 6, complete: true })
  })

  it(`a read stops at CI_LOG_READ_MAX and the next read goes on`, async () => {
    putGate = new Promise(() => {})
    const chunk = `x`.repeat(200 * 1024)
    for (let seq = 0; seq < 4; seq++) await appendLog(jobRow(), seq, chunk)
    const first = await readLog(jobRow(), 0)
    expect(first.text.length).toBe(3 * 200 * 1024)
    expect(first.text.length).toBeGreaterThanOrEqual(CI_LOG_READ_MAX)
    const second = await readLog(jobRow(), first.nextOffset)
    expect(second.text.length).toBe(200 * 1024)
  })

  it(`keeps the seq rules: a repeat is a no-op, a gap is refused, a finished job takes nothing`, async () => {
    await appendLog(jobRow(), 0, `a`)
    expect(await appendLog(jobRow(), 0, `a`)).toEqual({ ok: true, next: 1 })
    expect(await appendLog(jobRow(), 5, `b`)).toEqual({ ok: false, reason: `seq` })
    db.job.status = `completed`
    expect(await appendLog(jobRow(), 1, `b`)).toEqual({ ok: false, reason: `not_running` })
  })

  it(`two concurrent appends of the same seq store it once`, async () => {
    putGate = new Promise(() => {})
    const job = jobRow()
    const [a, b] = await Promise.all([appendLog(job, 0, `same\n`), appendLog(job, 0, `same\n`)])
    expect(a).toEqual({ ok: true, next: 1 })
    expect(b).toEqual({ ok: true, next: 1 })
    expect(db.job.logChunks).toEqual([5])
    expect(db.tail.size).toBe(1)
    expect((await readLog(jobRow(), 0)).text).toBe(`same\n`)
  })

  it(`a job concluded between the read and the append is not_running`, async () => {
    const job = jobRow()
    db.job.status = `completed`
    expect(await appendLog(job, 0, `late`)).toEqual({ ok: false, reason: `not_running` })
    expect(db.tail.size).toBe(0)
  })
})

describe(`slow storage`, () => {
  it(`an append returns at once while the bucket's PUT hangs`, async () => {
    let release!: () => void
    putGate = new Promise((resolve) => (release = resolve))
    const started = performance.now()
    for (let seq = 0; seq < 20; seq++) expect(await appendLog(jobRow(), seq, `line ${seq}\n`)).toEqual({ ok: true, next: seq + 1 })
    expect(performance.now() - started).toBeLessThan(500)
    // The flush is stuck on its first PUT; every chunk is still readable.
    expect(puts).toEqual([chunkKey(LOG_KEY, 0)])
    expect((await readLog(jobRow(), 0)).text).toBe(Array.from({ length: 20 }, (_, i) => `line ${i}\n`).join(``))
    // The store answers: the flush catches up, the tail drains, the same bytes.
    release()
    await settle()
    expect(db.tail.size).toBe(0)
    expect(bucket.size).toBe(20)
    expect((await readLog(jobRow(), 0)).text).toBe(Array.from({ length: 20 }, (_, i) => `line ${i}\n`).join(``))
  })

  it(`a failed PUT keeps the row; the watchdog's stale pass flushes it later`, async () => {
    putFails = true
    await appendLog(jobRow(), 0, `kept\n`)
    await settle()
    expect(db.tail.size).toBe(1)
    expect(bucket.size).toBe(0)
    expect((await readLog(jobRow(), 0)).text).toBe(`kept\n`)
    putFails = false
    // Not stale yet: left alone.
    expect(await flushStaleLogTails(new Date(0))).toBe(0)
    expect(await flushStaleLogTails(new Date(CI_LOG_TAIL_STALE_MS + 1))).toBe(1)
    expect(db.tail.size).toBe(0)
    expect(new TextDecoder().decode(bucket.get(chunkKey(LOG_KEY, 0)))).toBe(`kept\n`)
  })
})

describe(`what a failed flush logs (#PERF-33)`, () => {
  it(`a stalled bucket is an info line; rows stuck for hours are one error an hour`, async () => {
    const warn = vi.spyOn(console, `warn`).mockImplementation(() => {})
    const error = vi.spyOn(console, `error`).mockImplementation(() => {})
    const info = vi.spyOn(console, `log`).mockImplementation(() => {})
    try {
      putFails = true
      putError = Object.assign(new Error(`slow`), { name: `TimeoutError` })
      await appendLog(jobRow(), 0, `kept\n`)
      await settle()
      await flushStaleLogTails(new Date(CI_LOG_TAIL_STUCK_MS))
      expect(info).toHaveBeenCalledTimes(2)
      expect(warn).not.toHaveBeenCalled()
      expect(error).not.toHaveBeenCalled()
      const stuckAt = CI_LOG_TAIL_STUCK_MS + 1
      await flushStaleLogTails(new Date(stuckAt))
      await flushStaleLogTails(new Date(stuckAt + 60_000))
      expect(error).toHaveBeenCalledTimes(1)
      await flushStaleLogTails(new Date(stuckAt + 60 * 60_000))
      expect(error).toHaveBeenCalledTimes(2)
      putError = Object.assign(new Error(`no`), { name: `AccessDenied` })
      await flushStaleLogTails(new Date(stuckAt + 60 * 60_000 + 1))
      expect(warn).toHaveBeenCalledTimes(1)
      expect(db.tail.size).toBe(1)
    } finally {
      putFails = false
      putError = null
      warn.mockRestore()
      error.mockRestore()
      info.mockRestore()
    }
  })
})

describe(`end-of-job flush`, () => {
  it(`moves every remaining chunk to the bucket in seq order, then the tail is empty`, async () => {
    let release!: () => void
    putGate = new Promise((resolve) => (release = resolve))
    for (let seq = 0; seq < 5; seq++) await appendLog(jobRow(), seq, `${seq}`)
    db.job.status = `completed`
    flushJobLog(LOG_KEY)
    release()
    await settle()
    expect(puts.filter((key, i) => puts.indexOf(key) === i)).toEqual([0, 1, 2, 3, 4].map((seq) => chunkKey(LOG_KEY, seq)))
    expect(db.tail.size).toBe(0)
    expect(await readLog(jobRow(), 0)).toEqual({ text: `01234`, nextOffset: 5, complete: true })
    // Nothing left: a second flush uploads nothing.
    expect(await flushLogTail(LOG_KEY)).toBe(0)
  })

  it(`a flush asked for during a running one passes again (no chunk left behind)`, async () => {
    let release!: () => void
    putGate = new Promise((resolve) => (release = resolve))
    await appendLog(jobRow(), 0, `a`)
    const running = flushLogTail(LOG_KEY)
    await appendLog(jobRow(), 1, `b`)
    const again = flushLogTail(LOG_KEY)
    expect(again).toBe(running)
    release()
    await running
    expect(db.tail.size).toBe(0)
    expect([...bucket.keys()].sort()).toEqual([chunkKey(LOG_KEY, 0), chunkKey(LOG_KEY, 1)])
  })
})
