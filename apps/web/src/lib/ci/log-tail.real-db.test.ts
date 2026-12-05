// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciJobs, ciLogTail, ciRuns, repositories, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #PERF-33: the log tail against the real migrated Postgres: the append's
// transaction (row lock + conditional length) under truly concurrent
// appends, the bytea round trip, the flush deleting only what it stored, a
// re-queued attempt replacing a row, and the cascade with the job. The
// bucket is an in-memory map behind a faked `@/lib/storage`.

const ready = await probeRealDb(`SELECT to_regclass('public.ci_log_tail') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[log-tail.real-db] skipped: ${ready.reason}`)

const bucket = new Map<string, Uint8Array>()
vi.mock(`@/lib/storage`, () => ({
  uploadObject: vi.fn(async ({ key, body }: { key: string; body: Uint8Array }) => {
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

const { appendLog, readLog, flushLogTail, chunkKey } = await import(`@/lib/ci/logs`)

const madeTeams: string[] = []
afterAll(async () => {
  if (!ready.ok) return
  for (const id of madeTeams) await db.delete(teams).where(eq(teams.id, id))
})

async function runningJob() {
  const slug = `lt-${crypto.randomUUID().slice(0, 8)}`
  const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  madeTeams.push(team!.id)
  const [repo] = await db.insert(repositories).values({ teamId: team!.id, fullName: `org/${slug}` }).returning({ id: repositories.id })
  const [run] = await db
    .insert(ciRuns)
    .values({ teamId: team!.id, repositoryId: repo!.id, number: 1, name: `ci`, sha: `a`.repeat(40), trigger: `push` })
    .returning({ id: ciRuns.id })
  const id = crypto.randomUUID()
  await db.insert(ciJobs).values({
    id,
    teamId: team!.id,
    runId: run!.id,
    key: `build`,
    check: `build`,
    position: 0,
    status: `in_progress`,
    spec: {} as never,
    logKey: `ci-logs/${team!.id}/${id}`,
  })
  return id
}

const load = async (id: string) => (await db.select().from(ciJobs).where(eq(ciJobs.id, id)).limit(1))[0]!
const tailOf = (logKey: string) => db.select().from(ciLogTail).where(eq(ciLogTail.logKey, logKey))

describe.skipIf(!ready.ok)(`ci log tail (real Postgres)`, { timeout: 30_000 }, () => {
  it(`appends in order, reads from the tail, flushes to the bucket and empties the tail`, async () => {
    const id = await runningJob()
    const lines = [`héllo\n`, `wörld\n`, `\u{1F680} done\n`]
    for (const [seq, text] of lines.entries()) {
      const stale = await load(id)
      const appended = appendLog(stale, seq, text)
      expect(await appended).toEqual({ ok: true, next: seq + 1 })
    }
    const job = await load(id)
    expect(job.logChunks).toEqual(lines.map((l) => new TextEncoder().encode(l).byteLength))
    expect(job.logBytes).toBe(job.logChunks.reduce((a, b) => a + b, 0))
    expect((await readLog(job, 0)).text).toBe(lines.join(``))
    // The appends kicked flushes; one more settles any still running.
    await flushLogTail(job.logKey!)
    expect(await tailOf(job.logKey!)).toEqual([])
    expect(new TextDecoder().decode(bucket.get(chunkKey(job.logKey!, 2)))).toBe(lines[2])
    expect((await readLog(job, 0)).text).toBe(lines.join(``))
  })

  it(`concurrent appends of one job: each seq lands once, a gap is refused`, async () => {
    const id = await runningJob()
    const stale = await load(id)
    // Five racers for seq 0 from the same stale row, one for a gap.
    const results = await Promise.all([
      ...Array.from({ length: 5 }, () => appendLog(stale, 0, `zero\n`)),
      appendLog(stale, 2, `gap\n`),
    ])
    expect(results.slice(0, 5)).toEqual(Array.from({ length: 5 }, () => ({ ok: true, next: 1 })))
    expect(results[5]).toEqual({ ok: false, reason: `seq` })
    const job = await load(id)
    expect(job.logChunks).toEqual([5])
    expect(job.logBytes).toBe(5)
    // seq 1 from two racers at once.
    const both = await Promise.all([appendLog(job, 1, `one\n`), appendLog(job, 1, `one\n`)])
    expect(both).toEqual([{ ok: true, next: 2 }, { ok: true, next: 2 }])
    const after = await load(id)
    expect(after.logChunks).toEqual([5, 4])
    expect((await readLog(after, 0)).text).toBe(`zero\none\n`)
  })

  it(`a finished job takes no append; its tail goes with the job`, async () => {
    const id = await runningJob()
    const job = await load(id)
    await db.update(ciJobs).set({ status: `completed` }).where(eq(ciJobs.id, id))
    expect(await appendLog(job, 0, `late\n`)).toEqual({ ok: false, reason: `not_running` })
    expect(await tailOf(job.logKey!)).toEqual([])
    // A row left in the tail is deleted with its job.
    await db.insert(ciLogTail).values({ logKey: job.logKey!, seq: 0, jobId: id, body: Buffer.from(`x`) })
    await db.delete(ciJobs).where(eq(ciJobs.id, id))
    expect(await tailOf(job.logKey!)).toEqual([])
  })

  it(`a re-queued attempt's chunk replaces the first attempt's row`, async () => {
    const id = await runningJob()
    const job = await load(id)
    await db.insert(ciLogTail).values({ logKey: job.logKey!, seq: 0, jobId: id, body: Buffer.from(`old attempt\n`) })
    expect(await appendLog(job, 0, `new attempt\n`)).toEqual({ ok: true, next: 1 })
    await flushLogTail(job.logKey!)
    expect(new TextDecoder().decode(bucket.get(chunkKey(job.logKey!, 0)))).toBe(`new attempt\n`)
    expect(await tailOf(job.logKey!)).toEqual([])
  })
})
