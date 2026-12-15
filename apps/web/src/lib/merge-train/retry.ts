// #EXP-2580 (merge-train.json `pipeline.retry`): a red train run re-runs its
// failed jobs once on the same head, and the checks that pass on that retry
// count in the flake registry (`ci_flakes`).

import { and, eq, inArray, isNull, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciFlakes, ciRuns, commitChecks } from "@/db/schema"

const FAILED_RUN_STATES = [`failure`, `error`]

/** Re-run the failed jobs of every CI run at `sha` (GitHub Actions: its
 *  rerun-failed-jobs; ours: a failed-only re-run), then read `names` at
 *  `sha` as queued again. → how many runs re-ran (0 = nothing the forge
 *  could re-run: the verdict decides as it is). */
export async function retryFailedAt(repositoryId: string, sha: string, names: readonly string[]): Promise<number> {
  const runs = await db
    .select()
    .from(ciRuns)
    .where(and(eq(ciRuns.repositoryId, repositoryId), eq(ciRuns.sha, sha), inArray(ciRuns.state, FAILED_RUN_STATES)))
  let started = 0
  for (const run of runs) {
    try {
      if (run.provider === `github`) {
        const { rerunGithubRun } = await import(`@/lib/ci/github-runs`)
        await rerunGithubRun(run, true)
      } else {
        const { rerunRun } = await import(`@/lib/ci/runs`)
        await rerunRun({ runId: run.id, failedOnly: true, userId: null })
      }
      started++
    } catch (err) {
      console.warn(`[merge-train] the retry of CI run ${run.id} at ${sha} did not start`, err)
    }
  }
  if (started > 0) await requeueChecks(repositoryId, sha, names)
  return started
}

/** #EXP-2787: the retry of runs this server keeps no `ci_runs` row of (a
 *  bridged train's GitHub mirror): `start` asks the forge, then `names`
 *  read as queued again. → how many runs re-ran. */
export async function retryForgeRunsAt(repositoryId: string, sha: string, names: readonly string[], start: () => Promise<number>): Promise<number> {
  const started = await start().catch((err) => {
    console.warn(`[merge-train] the forge's retry at ${sha} did not start`, err)
    return 0
  })
  if (started > 0) await requeueChecks(repositoryId, sha, names)
  return started
}

async function requeueChecks(repositoryId: string, sha: string, names: readonly string[]): Promise<void> {
  if (names.length === 0) return
  await db
    .update(commitChecks)
    .set({ status: `queued`, conclusion: null, completedAt: null, updatedAt: new Date() })
    .where(and(eq(commitChecks.repositoryId, repositoryId), eq(commitChecks.sha, sha), inArray(commitChecks.name, [...names])))
}

/** #EXP-2787 (`pipeline.failFast`): stop what still runs at `sha` once the
 *  run is red: our CI's runs here (GitHub rows through GitHub), plus the
 *  forge's own (`cancel`, e.g. a bridged mirror's). Best effort. */
export async function cancelRunningAt(repositoryId: string, sha: string, cancel: (() => Promise<number>) | null): Promise<number> {
  const runs = await db
    .select()
    .from(ciRuns)
    .where(and(eq(ciRuns.repositoryId, repositoryId), eq(ciRuns.sha, sha), isNull(ciRuns.completedAt)))
  let asked = 0
  for (const run of runs) {
    try {
      if (run.provider === `github`) {
        // The forge's own cancel covers these when it has one.
        if (cancel) continue
        const { cancelGithubRun } = await import(`@/lib/ci/github-runs`)
        await cancelGithubRun(run)
      } else {
        const { cancelRun } = await import(`@/lib/ci/runs`)
        await cancelRun(run.id)
      }
      asked++
    } catch (err) {
      console.warn(`[merge-train] the cancel of CI run ${run.id} at ${sha} did not go through`, err)
    }
  }
  if (cancel) asked += await cancel().catch((err) => {
    console.warn(`[merge-train] the forge's cancel at ${sha} did not go through`, err)
    return 0
  })
  return asked
}

/** One flake per check name that passed on the retry. */
export async function recordFlakes(
  run: { id: string; teamId: string; repositoryId: string },
  sha: string,
  names: readonly string[],
  now: Date
): Promise<void> {
  for (const name of names) {
    await db
      .insert(ciFlakes)
      .values({ teamId: run.teamId, repositoryId: run.repositoryId, name, lastMergeTrainId: run.id, lastSha: sha, firstSeenAt: now, lastSeenAt: now })
      .onConflictDoUpdate({
        target: [ciFlakes.repositoryId, ciFlakes.name],
        set: { flakes: sql`${ciFlakes.flakes} + 1`, lastSeenAt: now, lastMergeTrainId: run.id, lastSha: sha, updatedAt: now },
      })
  }
}

/** The registry of a repository or a team, most flakes first. */
export function listFlakes(where: { teamId: string; repositoryId?: string | null }, limit = 50) {
  return db
    .select({
      repositoryId: ciFlakes.repositoryId,
      name: ciFlakes.name,
      flakes: ciFlakes.flakes,
      firstSeenAt: ciFlakes.firstSeenAt,
      lastSeenAt: ciFlakes.lastSeenAt,
      lastMergeTrainId: ciFlakes.lastMergeTrainId,
      lastSha: ciFlakes.lastSha,
    })
    .from(ciFlakes)
    .where(and(eq(ciFlakes.teamId, where.teamId), where.repositoryId ? eq(ciFlakes.repositoryId, where.repositoryId) : undefined))
    .orderBy(sql`${ciFlakes.flakes} desc`, sql`${ciFlakes.lastSeenAt} desc`)
    .limit(limit)
}
