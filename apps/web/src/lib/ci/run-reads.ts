// #EXP-2724: the CI reads the synced shapes no longer cover. Since #EXP-2722
// the ci-jobs shape carries only open jobs and those completed in the last
// 24–30 h, so:
// - `runJobs`: a finished run's jobs, on demand (tRPC `ci.runJobs`), in the
//   shape's columns (`CI_JOB_COLUMNS`) with its JSON caps (`lib/ci/sync-cap`);
//   the run page shows the union with the synced rows (ci-run.json DATA).
// - `repoCheckNames`: the required-checks field's suggestions (repo-ci.json
//   `checkSuggestions`): the checks of each pipeline's newest run, read from
//   the database (`ci.repoSettings` → `checks`).

import { asc, eq, inArray, sql } from "drizzle-orm"
import { requiredSuggestions } from "@exp/domain-contract/repo-ci"
import { ciJobs, ciRuns } from "@/db/schema"
import { db } from "@/db/connection"
import { capJsonArray, CI_JOB_SYNC_VALUE_MAX } from "@/lib/ci/sync-cap"

const iso = (value: Date | null): string | null => (value ? value.toISOString() : null)

/** One job as `ci.runJobs` answers: the synced columns (camelCase, the
 *  aliases every client's row decoder reads), timestamps as ISO text. */
export interface CiRunJobRead {
  id: string
  teamId: string
  runId: string
  key: string
  check: string
  position: number
  runsOn: unknown[]
  needs: unknown[]
  matrix: Record<string, string>
  timeoutMin: number
  status: string
  conclusion: string | null
  reason: string | null
  runnerDeviceId: string | null
  steps: unknown[]
  logKey: string | null
  logBytes: number
  queuedAt: string
  startedAt: string | null
  completedAt: string | null
  provider: string
  externalId: string | null
  externalUrl: string | null
  heldBy: string | null
  heldReason: string | null
  createdAt: string
  updatedAt: string
}

const fitsSync = (value: unknown) => new TextEncoder().encode(JSON.stringify(value) ?? `null`).byteLength <= CI_JOB_SYNC_VALUE_MAX

/** A run's jobs in planner order (ONE indexed query, `idx_ci_jobs_run`),
 *  the server-only columns left out. */
export async function runJobs(runId: string): Promise<CiRunJobRead[]> {
  const rows = await db
    .select({
      id: ciJobs.id,
      teamId: ciJobs.teamId,
      runId: ciJobs.runId,
      key: ciJobs.key,
      check: ciJobs.check,
      position: ciJobs.position,
      runsOn: ciJobs.runsOn,
      needs: ciJobs.needs,
      matrix: ciJobs.matrix,
      timeoutMin: ciJobs.timeoutMin,
      status: ciJobs.status,
      conclusion: ciJobs.conclusion,
      reason: ciJobs.reason,
      runnerDeviceId: ciJobs.runnerDeviceId,
      steps: ciJobs.steps,
      logKey: ciJobs.logKey,
      logBytes: ciJobs.logBytes,
      queuedAt: ciJobs.queuedAt,
      startedAt: ciJobs.startedAt,
      completedAt: ciJobs.completedAt,
      provider: ciJobs.provider,
      externalId: ciJobs.externalId,
      externalUrl: ciJobs.externalUrl,
      heldBy: ciJobs.heldBy,
      heldReason: ciJobs.heldReason,
      createdAt: ciJobs.createdAt,
      updatedAt: ciJobs.updatedAt,
    })
    .from(ciJobs)
    .where(eq(ciJobs.runId, runId))
    .orderBy(asc(ciJobs.position))
  return rows.map((row) => ({
    ...row,
    // #ERR-52: the shape's caps, so no client meets a row it could not hold.
    runsOn: capJsonArray(row.runsOn ?? []),
    needs: capJsonArray(row.needs ?? []),
    steps: capJsonArray(row.steps ?? []),
    matrix: fitsSync(row.matrix) ? (row.matrix ?? {}) : {},
    conclusion: row.conclusion ?? null,
    queuedAt: row.queuedAt.toISOString(),
    startedAt: iso(row.startedAt),
    completedAt: iso(row.completedAt),
    createdAt: row.createdAt.toISOString(),
    updatedAt: row.updatedAt.toISOString(),
  }))
}

/** The checks of each pipeline's newest run of the repository (repo-ci.json
 *  `requiredSuggestions` with nothing required). Two queries: the newest run
 *  per name, then their jobs' check names. */
export async function repoCheckNames(repositoryId: string): Promise<string[]> {
  const runs = await db
    .selectDistinctOn([ciRuns.name], { id: ciRuns.id, number: ciRuns.number, name: ciRuns.name })
    .from(ciRuns)
    .where(eq(ciRuns.repositoryId, repositoryId))
    .orderBy(ciRuns.name, sql`${ciRuns.number} desc`)
  if (runs.length === 0) return []
  const jobs = await db
    .selectDistinct({ runId: ciJobs.runId, check: ciJobs.check })
    .from(ciJobs)
    .where(inArray(ciJobs.runId, runs.map((run) => run.id)))
  return requiredSuggestions(runs, jobs, [])
}
