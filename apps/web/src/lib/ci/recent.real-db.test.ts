// @vitest-environment node
import { describe, expect, it } from "vitest"
import { inArray } from "drizzle-orm"
import { ciJobs, ciRuns, repositories, teams } from "@/db/schema"
import { inRollback, probeRealDb } from "@/test/real-db"
import { CI_JOBS_WINDOW_HOURS, sweepRecentCiJobs } from "./recent"

// #ERR-40 against the REAL migrated Postgres, inside a rolled-back
// transaction, at a `now` in 2000 so only this case's jobs are due: a job
// completed before the window leaves the shape, a younger one and an open
// one stay, and a second pass finds nothing.

const ready = await probeRealDb(`SELECT 1 AS ok FROM information_schema.columns WHERE table_name = 'ci_jobs' AND column_name = 'recent'`)
if (!ready.ok) console.info(`[ci recent.real-db] skipped: ${ready.reason}`)

const NOW = new Date(`2000-01-01T00:00:00.000Z`)
const hoursAgo = (hours: number) => new Date(NOW.getTime() - hours * 3_600_000)

describe.skipIf(!ready.ok)(`the ci-jobs shape's window`, () => {
  it(`drops only the jobs completed before it`, async () => {
    await inRollback(async (tx) => {
      const slug = `rec-${crypto.randomUUID().slice(0, 8)}`
      const [team] = await tx.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
      const teamId = team!.id
      const [repo] = await tx.insert(repositories).values({ teamId, fullName: `org/${slug}` }).returning({ id: repositories.id })
      const [run] = await tx
        .insert(ciRuns)
        .values({ teamId, repositoryId: repo!.id, number: 1, name: `ci`, sha: `a`.repeat(40), trigger: `push`, state: `success` })
        .returning({ id: ciRuns.id })
      const job = async (position: number, completedAt: Date | null) => {
        const [row] = await tx
          .insert(ciJobs)
          .values({
            teamId,
            runId: run!.id,
            key: `j${position}`,
            check: `j${position}`,
            position,
            status: completedAt ? `completed` : `queued`,
            completedAt,
            spec: {} as never,
          })
          .returning({ id: ciJobs.id })
        return row!.id
      }
      const old = await job(0, hoursAgo(CI_JOBS_WINDOW_HOURS + 1))
      const young = await job(1, hoursAgo(CI_JOBS_WINDOW_HOURS - 1))
      const open = await job(2, null)

      expect(await sweepRecentCiJobs(NOW, tx)).toBe(1)
      const rows = await tx.select({ id: ciJobs.id, recent: ciJobs.recent }).from(ciJobs).where(inArray(ciJobs.id, [old, young, open]))
      expect(new Map(rows.map((row) => [row.id, row.recent]))).toEqual(new Map([[old, false], [young, true], [open, true]]))
      expect(await sweepRecentCiJobs(NOW, tx)).toBe(0)
    })
  })
})
