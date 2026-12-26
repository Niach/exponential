// #ERR-40: the `ci-jobs` shape's window. `ci_jobs.recent` turns false once a
// job completed more than `CI_JOBS_WINDOW_HOURS` ago; the shape reads the
// column (`CI_JOBS_RECENT_CLAUSE`), so its filter is the same for good.
import { sql } from "drizzle-orm"
import { db } from "@/db/connection"

/** How long the `ci-jobs` shape keeps a completed job. */
export const CI_JOBS_WINDOW_HOURS = 24
/** One pass at most: a backlog drains over the next minutes. */
export const CI_JOBS_SWEEP_BATCH = 2000

type Executor = Pick<typeof db, `execute`>

/** Takes the jobs past the window out of the shape; returns how many. */
export async function sweepRecentCiJobs(now: Date = new Date(), executor: Executor = db): Promise<number> {
  const cutoff = new Date(now.getTime() - CI_JOBS_WINDOW_HOURS * 3_600_000)
  const rows = await executor.execute<{ id: string }>(sql`
    UPDATE ci_jobs SET recent = false WHERE id IN (
      SELECT id FROM ci_jobs WHERE recent AND completed_at < ${cutoff.toISOString()}::timestamptz
      ORDER BY completed_at LIMIT ${CI_JOBS_SWEEP_BATCH} FOR UPDATE SKIP LOCKED
    )
    RETURNING id
  `)
  return rows.rows.length
}
