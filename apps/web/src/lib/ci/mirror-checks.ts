// #EXP-2857: checks GitHub's runners report for a HOSTED PR. The PR lives on
// exp://, its branch reaches the repo's public GitHub mirror as a plain push,
// and workflows there (`rust-compiles.yml`, `ede-tests.yml`) check it without costing a
// runner device a slot. Only check names with this prefix count for a PR: any
// other workflow on a mirrored branch (a release-suite somebody dispatched)
// says nothing about it.
//
// Kept per commit (`commit_checks`) as well as on the PR: the check may finish
// before the PR is opened, and the repair snapshot rebuilds the PR's rows.

import { and, eq, inArray, like } from "drizzle-orm"
import { db } from "@/db/connection"
import { commitChecks, pullRequests, repositories } from "@/db/schema"
import type { RepositoryCiConfig } from "@exp/db-schema"
import { withRepoRequired } from "@/lib/ci/required"
import { writeCommitCheck } from "@/lib/merge-train/commit-checks"
import { deliveredMirrors, type GithubDelivery } from "@/lib/integrations/github-deliveries"
import { fetchGithubCheckRuns, writePullRequestChecks, type CheckInput } from "@/lib/integrations/pr-checks"
import { isMirrorCheck, MIRROR_CHECK_PREFIX } from "@/lib/ci/mirror-names"
import { LIVE_PR_STATES } from "@/lib/pr-merge-guard"

export { isMirrorCheck, MIRROR_CHECK_PREFIX }

/** The live hosted PRs whose branch `branch` of the delivery's mirror is:
 *  only of the hosted rows that connected that mirror through the delivering
 *  installation (#EXP-2863, `deliveredMirrors`). */
export async function hostedPullRequestsForMirror(delivery: GithubDelivery, branch: string | null) {
  if (!branch) return []
  const ids = await deliveredMirrors(delivery)
  if (ids.length === 0) return []
  return db
    .select({ id: pullRequests.id, ciConfig: repositories.ciConfig })
    .from(pullRequests)
    .innerJoin(repositories, eq(repositories.id, pullRequests.repositoryId))
    .where(
      and(
        inArray(pullRequests.repositoryId, ids),
        eq(repositories.provider, `ecode`),
        eq(pullRequests.head, branch),
        inArray(pullRequests.state, [...LIVE_PR_STATES])
      )
    )
}

/** A `github …` check run of a mirrored branch: per commit, and on the hosted
 *  PRs of that branch (a commit that is not the PR's tip is dropped there).
 *  → the PRs written. */
export async function writeMirrorCheck(args: { delivery: GithubDelivery; sha: string; branch: string | null; check: CheckInput }): Promise<number> {
  if (!isMirrorCheck(args.check.name)) return 0
  const repositoryIds = await deliveredMirrors(args.delivery)
  if (repositoryIds.length === 0) return 0
  await writeCommitCheck({ repositoryIds, sha: args.sha, check: args.check })
  const prs = await hostedPullRequestsForMirror(args.delivery, args.branch)
  for (const pr of prs) {
    await writePullRequestChecks({
      pullRequestId: pr.id,
      headSha: args.sha,
      checks: [args.check],
      required: new Set(withRepoRequired(pr.ciConfig, [])),
    })
  }
  return prs.length
}

/** The `github …` checks known at a hosted repo's commit. */
export async function mirrorChecksAt(repositoryId: string, sha: string): Promise<CheckInput[]> {
  const rows = await db
    .select()
    .from(commitChecks)
    .where(and(eq(commitChecks.repositoryId, repositoryId), eq(commitChecks.sha, sha), like(commitChecks.name, `${MIRROR_CHECK_PREFIX}%`)))
  return rows.map((row) => ({
    name: row.name,
    status: row.status,
    conclusion: row.conclusion,
    startedAt: row.startedAt,
    completedAt: row.completedAt,
    detailsUrl: row.detailsUrl,
  }))
}

/** `mirrorChecksAt`, re-read from GitHub while one is unfinished or a
 *  required one is missing (a lost delivery). GitHub unreadable = the rows. */
export async function repairMirrorChecks(repositoryId: string, sha: string, config: RepositoryCiConfig | null): Promise<CheckInput[]> {
  const known = await mirrorChecksAt(repositoryId, sha)
  const wanted = withRepoRequired(config, []).filter(isMirrorCheck)
  const open = known.some((c) => c.status !== `completed`) || wanted.some((name) => !known.some((c) => c.name === name))
  if (!open) return known
  const { bridgeTarget, mirrorTargetOf } = await import(`@/lib/ci/train-bridge`)
  const target = await mirrorTargetOf(repositoryId)
  if (!target) return known
  const { token } = await bridgeTarget(repositoryId, target)
  const read = token ? await fetchGithubCheckRuns(target, sha, token) : null
  const remote = (read?.checks ?? []).filter((c) => isMirrorCheck(c.name))
  // Read with this row's own credentials: written to this row only.
  for (const check of remote) await writeCommitCheck({ repositoryIds: [repositoryId], sha, check, current: true })
  return [...remote, ...known.filter((c) => !remote.some((r) => r.name === c.name))]
}
