// #EXP-2721: CI history retention. Nothing ever deleted `ci_runs` /
// `ci_jobs` (prod 2026-12-11: 98k jobs in 4 weeks, growing 3–13k a day), so
// the table, its indexes and every client's sync kept growing. A finished
// run older than the CI page's window (ci-page.json `limits.recentDays`: the
// list never shows it) goes with its jobs (cascade: `ci_jobs`, `ci_log_tail`;
// the bucket's log chunks follow in `sweepOrphanLogs`, and the team's
// storage counts only the jobs that remain), EXCEPT:
// - a run not finished (state pending, or a job not completed);
// - the newest finished run of its repository, provider, pipeline and ref
//   (a branch nobody pushed for weeks keeps its last result);
// - a run of a live pull request (open or draft) or of a live merge queue
//   run (`dispatching` / `testing`).
// Hourly from the watchdog, bounded batches, oldest first. Off until
// `CI_RETENTION=apply`: by default it only counts and logs what it would
// delete (the prod dry run before the first apply).

import { sql } from "drizzle-orm"
import { CI_PAGE_LIMITS } from "@exp/domain-contract/ci-page"
import { db } from "@/db/connection"

export const CI_RETENTION = {
  /** The CI page's window: nothing older is shown anywhere. */
  days: CI_PAGE_LIMITS.recentDays,
  /** Runs per DELETE (≈ 10 jobs each): short statements. */
  batch: 200,
  /** Batches per pass: 2,000 runs ≈ 20k jobs an hour, above the peak day. */
  batchesPerPass: 10,
  /** A pass at most this often (the watchdog ticks every minute). */
  everyMs: 60 * 60_000,
} as const

type Executor = Pick<typeof db, `execute`>

const DAY_MS = 24 * 60 * 60 * 1000

/** The runs due for deletion at `now` (the WHERE every pass shares). */
function dueRuns(cutoff: Date) {
  return sql`
    SELECT r.id
    FROM ci_runs r
    WHERE r.state <> 'pending'
      AND coalesce(r.completed_at, r.updated_at, r.created_at) < ${cutoff.toISOString()}::timestamptz
      AND NOT EXISTS (SELECT 1 FROM ci_jobs j WHERE j.run_id = r.id AND j.status <> 'completed')
      -- A re-run with open jobs still reads what it re-runs (secretsReachRun).
      AND r.id NOT IN (
        SELECT a.rerun_of
        FROM ci_jobs j JOIN ci_runs a ON a.id = j.run_id
        WHERE j.status <> 'completed' AND a.rerun_of IS NOT NULL
      )
      AND r.id NOT IN (
        -- One sort of the table, never a probe per candidate.
        SELECT DISTINCT ON (n.repository_id, n.provider, n.name, n.ref) n.id
        FROM ci_runs n
        WHERE n.state <> 'pending'
        ORDER BY n.repository_id, n.provider, n.name, n.ref, n.created_at DESC, n.id DESC
      )
      AND NOT EXISTS (
        SELECT 1 FROM pull_requests p
        WHERE p.id = r.pull_request_id AND p.state IN ('open', 'draft')
      )
      AND NOT EXISTS (
        SELECT 1 FROM merge_trains t
        WHERE t.id = r.merge_train_id AND t.state IN ('dispatching', 'testing')
      )
    ORDER BY coalesce(r.completed_at, r.updated_at, r.created_at), r.id
  `
}

export interface CiRetentionCount {
  runs: number
  jobs: number
  logBytes: number
}

/** What a full retention would delete at `now` (the dry run). */
export async function countCiRetention(now: Date = new Date(), executor: Executor = db): Promise<CiRetentionCount> {
  const cutoff = new Date(now.getTime() - CI_RETENTION.days * DAY_MS)
  const rows = await executor.execute<{ runs: string; jobs: string; log_bytes: string }>(sql`
    WITH due AS (${dueRuns(cutoff)})
    SELECT
      (SELECT count(*) FROM due)::bigint AS runs,
      count(j.id)::bigint AS jobs,
      coalesce(sum(j.log_bytes), 0)::bigint AS log_bytes
    FROM ci_jobs j
    WHERE j.run_id IN (SELECT id FROM due)
  `)
  const row = rows.rows[0]
  return { runs: Number(row?.runs ?? 0), jobs: Number(row?.jobs ?? 0), logBytes: Number(row?.log_bytes ?? 0) }
}

/** Deletes at most `batches` batches of due runs (their jobs cascade);
 *  returns the runs deleted. */
export async function applyCiRetention(
  now: Date = new Date(),
  executor: Executor = db,
  batches: number = CI_RETENTION.batchesPerPass
): Promise<number> {
  const cutoff = new Date(now.getTime() - CI_RETENTION.days * DAY_MS)
  let deleted = 0
  for (let i = 0; i < batches; i++) {
    const rows = await executor.execute<{ id: string }>(sql`
      DELETE FROM ci_runs WHERE id IN (${dueRuns(cutoff)} LIMIT ${CI_RETENTION.batch})
      RETURNING id
    `)
    const gone = rows.rows.length
    deleted += gone
    if (gone < CI_RETENTION.batch) break
  }
  return deleted
}

let lastPass = 0

/** The watchdog's hourly pass: applies when `CI_RETENTION=apply`, else
 *  logs the dry run's count. Returns the runs deleted (0 on a dry run). */
export async function ciRetentionPass(now: Date = new Date(), mode: string | undefined = process.env.CI_RETENTION): Promise<number> {
  if (mode === `off` || now.getTime() - lastPass < CI_RETENTION.everyMs) return 0
  lastPass = now.getTime()
  if (mode === `apply`) {
    const runs = await applyCiRetention(now)
    if (runs > 0) console.info(`[ci-retention] deleted ${runs} runs older than ${CI_RETENTION.days} days (their jobs cascade)`)
    return runs
  }
  const count = await countCiRetention(now)
  console.info(
    `[ci-retention] dry run (CI_RETENTION=apply deletes): ${count.runs} runs, ${count.jobs} jobs, ${count.logBytes} log bytes older than ${CI_RETENTION.days} days`
  )
  return 0
}
