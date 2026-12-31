// #EXP-2994 (pr-checks.json FIRST): a team owner puts a pull request first:
// its waiting jobs are the next ones to start, before everything of the team
// that waits, merge trains included. It holds until the checks at its head
// passed (a red check or a push keeps it) or the pull request is closed.
import { and, eq, inArray, isNotNull, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { pullRequests, repositories, users, type RepositoryCiConfig } from "@/db/schema"
import { ciEnabled } from "@/lib/ci/enabled"
import { dispatchQueued } from "@/lib/ci/runs"
import { LIVE_PR_STATES } from "@/lib/pr-merge-guard"

/** Puts it first (`by` = who chose it) or ends that. → why not, null = done. */
export async function setChecksFirst(pullRequestId: string, first: boolean, by: string, now: Date = new Date()): Promise<{ refused: string | null }> {
  const [pr] = await db
    .select({
      number: pullRequests.number,
      teamId: pullRequests.teamId,
      state: pullRequests.state,
      checksState: pullRequests.checksState,
      provider: repositories.provider,
      ciConfig: repositories.ciConfig,
    })
    .from(pullRequests)
    .innerJoin(repositories, eq(repositories.id, pullRequests.repositoryId))
    .where(eq(pullRequests.id, pullRequestId))
    .limit(1)
  if (!pr) return { refused: `Pull request not found` }
  if (first) {
    if (!(LIVE_PR_STATES as readonly string[]).includes(pr.state)) return { refused: `#${pr.number} is not open: none of its checks waits.` }
    if (!ciEnabled({ provider: pr.provider, ciConfig: pr.ciConfig as RepositoryCiConfig | null })) return { refused: `#${pr.number}'s checks do not run on the team's own CI runners, so their order can't be changed here.` }
    if (pr.checksState === `success`) return { refused: `#${pr.number}'s checks are done: none of them waits.` }
  }
  await db
    .update(pullRequests)
    .set({ checksFirstAt: first ? now : null, checksFirstBy: first ? by : null })
    .where(eq(pullRequests.id, pullRequestId))
  if (first) await dispatchQueued({ teamId: pr.teamId }, now)
  return { refused: null }
}

/** Who put it first and since when; null = nobody. */
export async function checksFirst(pullRequestId: string): Promise<{ by: string | null; since: string } | null> {
  const [row] = await db
    .select({ at: pullRequests.checksFirstAt, by: users.name })
    .from(pullRequests)
    .leftJoin(users, eq(users.id, pullRequests.checksFirstBy))
    .where(and(eq(pullRequests.id, pullRequestId), isNotNull(pullRequests.checksFirstAt), inArray(pullRequests.state, [...LIVE_PR_STATES])))
    .limit(1)
  return row ? { by: row.by, since: row.at!.toISOString() } : null
}

/** A run of ours passed: its pull request stops going first once the newest
 *  run of each pipeline at that commit did. */
export async function endChecksFirst(runId: string): Promise<void> {
  await db.execute(sql`
    UPDATE pull_requests p SET checks_first_at = NULL, checks_first_by = NULL
    FROM ci_runs r
    WHERE r.id = ${runId} AND r.state = 'success' AND p.id = r.pull_request_id AND p.checks_first_at IS NOT NULL
      AND NOT EXISTS (
        SELECT 1 FROM ci_runs o
        WHERE o.pull_request_id = p.id AND o.provider = r.provider AND o.sha = r.sha AND o.state <> 'success'
          AND NOT EXISTS (SELECT 1 FROM ci_runs n WHERE n.pull_request_id = p.id AND n.provider = r.provider AND n.name = o.name AND n.number > o.number)
      )
  `)
}
