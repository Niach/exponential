// #EXP-1617: the bridge between `ci_jobs` rows and @exp/ecode's runner
// scheduler (fixtures/runner.json). Every state change of a run's jobs goes
// through `schedule` on the run's rows, so the server applies EXACTLY the
// spec's rules (the skip chain, timeouts, lost runners, the queued flag);
// this file only converts rows to the spec's state and back.

import type { CiJob } from "@exp/db-schema"
import { isFailingConclusion, type CheckConclusion, type Job as SpecJob, type Runner as SpecRunner, type RunnerState } from "@exp/ecode"
import { ciRunConclusion, type CiRunConclusion } from "@exp/domain-contract/ci-run"

/** A job row as the scheduler sees it. */
export function specJob(row: CiJob): SpecJob {
  return {
    id: row.id,
    check: row.check,
    runsOn: row.runsOn,
    needs: row.needs,
    timeoutMin: row.timeoutMin,
    status: row.status,
    conclusion: (row.conclusion as SpecJob[`conclusion`]) ?? null,
    runner: row.runnerDeviceId,
    queuedAt: row.queuedAt.getTime(),
    startedAt: row.startedAt?.getTime() ?? null,
    completedAt: row.completedAt?.getTime() ?? null,
    flagged: row.queuedFlaggedAt !== null,
    reason: row.reason,
    requeued: row.requeuedAt !== null,
  }
}

/** The run's scheduler state: its jobs in queue order and the runners that
 *  run them. `lastSeen` = the runner's newest sign of life (its device
 *  heartbeat or a job beat). `expected` = each check's last run duration on
 *  the repository (ms), the claim order's `expectMs` (#EXP-1862). */
export function runState(
  rows: readonly CiJob[],
  runners: ReadonlyArray<{ id: string; labels: string[]; slots: number; lastSeen: number }>,
  expected?: ReadonlyMap<string, number>
): RunnerState {
  const jobs = [...rows]
    .sort((a, b) => a.position - b.position)
    .map((row) => ({ ...specJob(row), expectMs: expected?.get(row.check) ?? null }))
  const spec: SpecRunner[] = runners.map((runner) => ({
    ...runner,
    running: jobs.filter((job) => job.status === `in_progress` && job.runner === runner.id).map((job) => job.id),
  }))
  return { jobs, runners: spec }
}

/** The columns of a row that moved, as an update set (empty = unchanged). */
export function jobDiff(row: CiJob, next: SpecJob): Partial<CiJob> {
  const set: Partial<CiJob> = {}
  if (next.status !== row.status) set.status = next.status
  if ((next.conclusion ?? null) !== (row.conclusion ?? null)) set.conclusion = next.conclusion
  if ((next.reason ?? null) !== (row.reason ?? null)) set.reason = next.reason
  if ((next.runner ?? null) !== (row.runnerDeviceId ?? null)) set.runnerDeviceId = next.runner
  const startedAt = next.startedAt === null ? null : new Date(next.startedAt)
  if ((startedAt?.getTime() ?? null) !== (row.startedAt?.getTime() ?? null)) set.startedAt = startedAt
  const completedAt = next.completedAt === null ? null : new Date(next.completedAt)
  if ((completedAt?.getTime() ?? null) !== (row.completedAt?.getTime() ?? null)) set.completedAt = completedAt
  if (next.flagged && row.queuedFlaggedAt === null) set.queuedFlaggedAt = new Date()
  if (next.queuedAt !== row.queuedAt.getTime()) set.queuedAt = new Date(next.queuedAt)
  // #EXP-2193: handed back once. The cut attempt's token, dispatch, beats,
  // steps and log are reset: the next claim starts the job afresh.
  if (next.requeued && row.requeuedAt === null) {
    Object.assign(set, {
      requeuedAt: new Date(next.queuedAt),
      jobTokenHash: null,
      secretsFetchedAt: null,
      dispatchedDeviceId: null,
      dispatchedAt: null,
      lastBeatAt: null,
      logKey: null,
      logBytes: 0,
      logChunks: [],
      steps: row.steps.map((step) => ({ ...step, status: `queued` as const, conclusion: null, startedAt: null, completedAt: null })),
    })
  }
  return set
}

/** The run's rollup (runner.json): failure wins (a cancelled job too: a
 *  stopped run never passes), then pending, then success. */
export function rollupOf(jobs: ReadonlyArray<Pick<SpecJob, `status` | `conclusion`>>): `pending` | `success` | `failure` {
  const failing = (job: Pick<SpecJob, `status` | `conclusion`>) =>
    job.status === `completed` && job.conclusion !== null && (isFailingConclusion(job.conclusion as CheckConclusion) || job.conclusion === `cancelled`)
  if (jobs.some(failing)) return `failure`
  if (jobs.some((job) => job.status !== `completed`)) return `pending`
  return `success`
}

/** #EXP-2724: `ci_runs.conclusion` for a rollup over its jobs (ci-run.json
 *  `runStatus`'s rule: a failure whose stopped jobs were all cancelled is
 *  `cancelled`); null while pending. Written with every `state`. */
export function conclusionOf(rollup: `pending` | `success` | `failure`, jobs: ReadonlyArray<Pick<SpecJob, `status` | `conclusion`>>): CiRunConclusion | null {
  return ciRunConclusion(rollup, jobs)
}

/** The labels a runner device offers: its settings' labels plus its OS. */
export function runnerLabels(platform: string | null, labels: readonly string[] | undefined): string[] {
  const os = platform === `macos` || platform === `darwin` ? `mac` : platform === `linux` ? `linux` : platform === `windows` ? `windows` : null
  return [...new Set([...(os ? [os] : []), ...(labels ?? []).map((label) => label.toLowerCase())])]
}
