// #EXP-1617: our own CI's checks of a PR at a commit, as check inputs (the
// newest run's job per check name). The GitHub repair snapshot merges them
// in, so a repair read never drops the rows our runner wrote.

import { and, desc, eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciJobs, ciRuns, teams, type CiJob } from "@/db/schema"
import type { CheckInput } from "@/lib/integrations/pr-checks"
import { ciRunUrl, OWN_CI } from "@/lib/ci/runs"
import { WAITING_JOB_KEY } from "@/lib/ci/waiting-job"

export async function ownPullRequestChecks(pullRequestId: string, sha: string): Promise<CheckInput[]> {
  const rows = await db
    .select({ job: ciJobs, runId: ciRuns.id, slug: teams.slug })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .innerJoin(teams, eq(teams.id, ciRuns.teamId))
    .where(and(eq(ciRuns.pullRequestId, pullRequestId), eq(ciRuns.sha, sha), eq(ciRuns.provider, OWN_CI)))
    .orderBy(desc(ciRuns.number))
  const seen = new Map<string, CheckInput>()
  for (const { job, runId, slug } of rows) {
    // #EXP-2942: an older run that was never planned says nothing once a
    // newer one is there.
    if (seen.has(job.check) || (job.key === WAITING_JOB_KEY && runId !== rows[0]!.runId)) continue
    seen.set(job.check, {
      name: job.check,
      status: job.status,
      conclusion: job.conclusion,
      startedAt: job.startedAt ?? (job.status === `queued` ? job.queuedAt : null),
      completedAt: job.completedAt,
      detailsUrl: ciRunUrl(slug, runId, job.id),
    })
  }
  return [...seen.values()]
}

/** #FEED-407 (emcp pr-get.json): job `jobId` when it is one of this PR's
 *  own-CI jobs at its head commit (its repository, its pull request, its
 *  head sha), else null. `pr get` reads a check's log only through this, so
 *  a details URL naming any other job (another PR's, a push run's, another
 *  repository's or team's) reads nothing. */
export async function ownCiJobOfPullRequest(
  pr: { id: string; repositoryId: string; headSha: string | null },
  jobId: string
): Promise<CiJob | null> {
  if (!pr.headSha) return null
  const [row] = await db
    .select({ job: ciJobs })
    .from(ciJobs)
    .innerJoin(ciRuns, eq(ciRuns.id, ciJobs.runId))
    .where(
      and(
        eq(ciJobs.id, jobId),
        eq(ciJobs.teamId, ciRuns.teamId),
        eq(ciRuns.repositoryId, pr.repositoryId),
        eq(ciRuns.pullRequestId, pr.id),
        eq(ciRuns.sha, pr.headSha),
        eq(ciRuns.provider, OWN_CI)
      )
    )
    .limit(1)
  return row?.job ?? null
}
