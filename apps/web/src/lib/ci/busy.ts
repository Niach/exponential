import { and, eq, gt, inArray, isNotNull, isNull, sql } from "drizzle-orm"
import { RUNNER_LOST_MS } from "@exp/ecode"
import { ciJobs, ciRuns, devices, type DeviceRunnerSettings } from "@/db/schema"
import type { Tx } from "@/lib/sessions/tx"
import { servesTeam } from "@/lib/ci/serves-team"
import { CI_RUNNER_CAP } from "@/lib/ci/standing"
import { runnerLabels } from "@/lib/ci/state"

/** #EXP-2994 (pr-checks.json `queuedText`): whether every one of the pull
 *  request's queued checks `names` is a job of our own CI that a runner of
 *  its team could take and that runner is online and running others: the job
 *  waits its turn, nothing is stuck. */
export async function waitsItsTurn(tx: Pick<Tx, `select` | `selectDistinct`>, pullRequestId: string, names: readonly string[], now: Date): Promise<boolean> {
  const jobs = await tx
    .select({ teamId: ciJobs.teamId, check: ciJobs.check, runsOn: ciJobs.runsOn })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .where(
      and(
        eq(ciRuns.pullRequestId, pullRequestId),
        eq(ciRuns.state, `pending`),
        eq(ciJobs.provider, `exponential`),
        eq(ciJobs.status, `queued`),
        isNull(ciJobs.heldReason),
        inArray(ciJobs.check, [...names])
      )
    )
  if (jobs.length === 0 || names.some((name) => !jobs.some((job) => job.check === name))) return false
  const runners = await tx
    .select({ id: devices.id, platform: devices.platform, runner: devices.runner })
    .from(devices)
    .where(
      and(
        servesTeam(jobs[0]!.teamId),
        isNull(devices.spaceHostId),
        sql`${devices.caps} ? ${CI_RUNNER_CAP}`,
        gt(devices.lastSeenAt, new Date(now.getTime() - RUNNER_LOST_MS))
      )
    )
  if (runners.length === 0) return false
  const running = await tx
    .selectDistinct({ id: ciJobs.runnerDeviceId })
    .from(ciJobs)
    .where(and(eq(ciJobs.status, `in_progress`), isNotNull(ciJobs.runnerDeviceId), inArray(ciJobs.runnerDeviceId, runners.map((runner) => runner.id))))
  const labels = runners
    .filter((runner) => running.some((row) => row.id === runner.id))
    .map((runner) => runnerLabels(runner.platform, (runner.runner as DeviceRunnerSettings | null)?.labels))
  return jobs.every((job) => labels.some((offered) => job.runsOn.every((label) => offered.includes(label))))
}
