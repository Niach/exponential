// @vitest-environment node
import { describe, expect, it } from "vitest"
import { inArray, sql } from "drizzle-orm"
import { ciJobs, ciLogTail, ciRuns, mergeTrains, pullRequests, repositories, teams } from "@/db/schema"
import { inRollback, probeRealDb, type RealDbTx } from "@/test/real-db"
import { applyCiRetention, CI_RETENTION, countCiRetention } from "./retention"

// #EXP-2721 against the REAL migrated Postgres, inside a rolled-back
// transaction: a finished run older than the CI page's window goes with its
// jobs and log tail; a younger one, a pending one, one with an open job, the
// newest finished run of its pipeline + ref, a live PR's and a live merge
// queue run's stay; the backlog drains in bounded batches. The retention
// scans the whole table, so it runs at a `now` in 2000 and only this case's
// backdated rows are that old.

const ready = await probeRealDb(`SELECT to_regclass('public.ci_jobs') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[ci retention.real-db] skipped: ${ready.reason}`)

const NOW = new Date(`2000-01-01T00:00:00.000Z`)
const DAY = 24 * 60 * 60 * 1000
const ago = (days: number) => new Date(NOW.getTime() - days * DAY)

async function fixture(tx: RealDbTx) {
  const slug = `ret-${crypto.randomUUID().slice(0, 8)}`
  const [team] = await tx.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  const teamId = team!.id
  const [repo] = await tx.insert(repositories).values({ teamId, fullName: `org/${slug}` }).returning({ id: repositories.id })
  const repositoryId = repo!.id
  let number = 0
  const run = async (opts: {
    daysAgo: number
    ref?: string | null
    name?: string
    state?: string
    jobs?: Array<`completed` | `queued` | `in_progress`>
    pullRequestId?: string
    mergeTrainId?: string
    rerunOf?: string
  }) => {
    const at = ago(opts.daysAgo)
    const [row] = await tx
      .insert(ciRuns)
      .values({
        teamId,
        repositoryId,
        number: ++number,
        name: opts.name ?? `ci`,
        sha: `a`.repeat(40),
        ref: opts.ref === undefined ? `feat` : opts.ref,
        trigger: `push`,
        state: opts.state ?? `success`,
        pullRequestId: opts.pullRequestId ?? null,
        mergeTrainId: opts.mergeTrainId ?? null,
        rerunOf: opts.rerunOf ?? null,
        createdAt: at,
        startedAt: at,
        completedAt: opts.state === `pending` ? null : at,
      })
      .returning({ id: ciRuns.id })
    for (const [position, status] of (opts.jobs ?? [`completed`, `completed`]).entries()) {
      const id = crypto.randomUUID()
      await tx.insert(ciJobs).values({
        id,
        teamId,
        runId: row!.id,
        key: `job${position}`,
        check: `job${position}`,
        position,
        status,
        conclusion: status === `completed` ? `success` : null,
        spec: {} as never,
        logKey: `ci-logs/${teamId}/${id}`,
        logBytes: 100,
        completedAt: status === `completed` ? at : null,
      })
      await tx.insert(ciLogTail).values({ logKey: `ci-logs/${teamId}/${id}`, seq: 0, jobId: id, body: Buffer.from(`log`) })
    }
    return row!.id
  }
  return { teamId, repositoryId, run }
}

describe.skipIf(!ready.ok)(`ci retention (real db)`, { timeout: 60_000 }, () => {
  it(`deletes only finished runs past the window, with their jobs and log tail`, async () => {
    await inRollback(async (tx) => {
      const { teamId, repositoryId, run } = await fixture(tx)
      const days = CI_RETENTION.days
      const old = await run({ daysAgo: days + 5 })
      const oldFailed = await run({ daysAgo: days + 4, state: `failure` })
      const young = await run({ daysAgo: days - 1 })
      const pending = await run({ daysAgo: days + 3, state: `pending`, jobs: [`queued`] })
      const openJob = await run({ daysAgo: days + 3, jobs: [`completed`, `in_progress`] })
      // The newest finished run of `ci` on `stale-branch` stays however old.
      const lastOfBranch = await run({ daysAgo: days + 10, ref: `stale-branch` })
      const olderOfBranch = await run({ daysAgo: days + 11, ref: `stale-branch` })
      // …and of another pipeline on the same ref, and of a bare commit.
      const lastOfOtherPipeline = await run({ daysAgo: days + 9, name: `nightly` })
      const lastBare = await run({ daysAgo: days + 9, ref: null })
      const olderBare = await run({ daysAgo: days + 12, ref: null })
      const [openPr] = await tx
        .insert(pullRequests)
        .values({ teamId, repositoryId, number: 1, url: `https://x/1`, head: `feat`, base: `main` })
        .returning({ id: pullRequests.id })
      const [mergedPr] = await tx
        .insert(pullRequests)
        .values({ teamId, repositoryId, number: 2, url: `https://x/2`, head: `feat2`, base: `main`, state: `merged` })
        .returning({ id: pullRequests.id })
      const ofOpenPr = await run({ daysAgo: days + 6, pullRequestId: openPr!.id })
      const ofMergedPr = await run({ daysAgo: days + 6, pullRequestId: mergedPr!.id })
      const [liveTrain] = await tx
        .insert(mergeTrains)
        .values({ teamId, repositoryId, base: `main`, units: [], state: `testing` })
        .returning({ id: mergeTrains.id })
      const [doneTrain] = await tx
        .insert(mergeTrains)
        .values({ teamId, repositoryId, base: `main`, units: [], state: `landed` })
        .returning({ id: mergeTrains.id })
      const ofLiveTrain = await run({ daysAgo: days + 7, mergeTrainId: liveTrain!.id })
      const ofDoneTrain = await run({ daysAgo: days + 7, mergeTrainId: doneTrain!.id })
      // The newest finished `ci` on `feat` (a younger one) keeps nothing older alive.
      const all = [old, oldFailed, young, pending, openJob, lastOfBranch, olderOfBranch, lastOfOtherPipeline, lastBare, olderBare, ofOpenPr, ofMergedPr, ofLiveTrain, ofDoneTrain]
      const due = [old, oldFailed, olderOfBranch, olderBare, ofMergedPr, ofDoneTrain]

      expect(await countCiRetention(NOW, tx)).toEqual({ runs: due.length, jobs: due.length * 2, logBytes: due.length * 200 })

      expect(await applyCiRetention(NOW, tx)).toBe(due.length)
      const left = await tx.select({ id: ciRuns.id }).from(ciRuns).where(inArray(ciRuns.id, all))
      expect(left.map((r) => r.id).sort()).toEqual(all.filter((id) => !due.includes(id)).sort())
      expect(await tx.select({ id: ciJobs.id }).from(ciJobs).where(inArray(ciJobs.runId, due))).toEqual([])
      const tails = await tx.execute<{ n: string }>(sql`SELECT count(*)::text AS n FROM ci_log_tail WHERE log_key LIKE ${`ci-logs/${teamId}/%`}`)
      expect(Number(tails.rows[0]!.n)).toBe((all.length - due.length) * 2 - 1)
      expect(await applyCiRetention(NOW, tx)).toBe(0)
      expect(await countCiRetention(NOW, tx)).toEqual({ runs: 0, jobs: 0, logBytes: 0 })
    })
  })

  it(`a run stays while a re-run of it has open jobs`, async () => {
    await inRollback(async (tx) => {
      const { run } = await fixture(tx)
      const days = CI_RETENTION.days
      const rerunOpen = await run({ daysAgo: days + 9 })
      const rerunDone = await run({ daysAgo: days + 8 })
      const open = await run({ daysAgo: 1, state: `pending`, jobs: [`completed`, `queued`], rerunOf: rerunOpen })
      const done = await run({ daysAgo: 1, rerunOf: rerunDone })
      await applyCiRetention(NOW, tx)
      const left = await tx.select({ id: ciRuns.id, rerunOf: ciRuns.rerunOf }).from(ciRuns).where(inArray(ciRuns.id, [rerunOpen, rerunDone, open, done]))
      expect(new Map(left.map((row) => [row.id, row.rerunOf]))).toEqual(new Map([[rerunOpen, null], [open, rerunOpen], [done, null]]))
    })
  })

  it(`a backlog drains in bounded batches, oldest first`, async () => {
    await inRollback(async (tx) => {
      const { teamId, repositoryId } = await fixture(tx)
      const extra = 7
      const total = CI_RETENTION.batch + extra
      // `total` finished runs of one pipeline + ref, all past the window;
      // the newest of them is kept.
      await tx.execute(sql`
        INSERT INTO ci_runs (team_id, repository_id, number, name, sha, ref, trigger, state, created_at, completed_at)
        SELECT ${teamId}, ${repositoryId}, g, 'ci', repeat('b', 40), 'main', 'push', 'success',
               ${ago(CI_RETENTION.days + 1).toISOString()}::timestamptz - g * interval '1 minute',
               ${ago(CI_RETENTION.days + 1).toISOString()}::timestamptz - g * interval '1 minute'
        FROM generate_series(1, ${total}) AS g
      `)
      expect(await applyCiRetention(NOW, tx, 1)).toBe(CI_RETENTION.batch)
      // Oldest first: the highest numbers (earliest) went.
      const left = await tx.execute<{ n: number }>(sql`SELECT number AS n FROM ci_runs WHERE repository_id = ${repositoryId} ORDER BY number`)
      expect(left.rows.map((r) => Number(r.n))).toEqual(Array.from({ length: extra }, (_, i) => i + 1))
      expect(await applyCiRetention(NOW, tx)).toBe(extra - 1)
      const kept = await tx.execute<{ n: number }>(sql`SELECT number AS n FROM ci_runs WHERE repository_id = ${repositoryId}`)
      expect(kept.rows.map((r) => Number(r.n))).toEqual([1])
    })
  })
})
