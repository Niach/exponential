import { eq } from "drizzle-orm"
import { alias } from "drizzle-orm/pg-core"
import { pullRequests } from "@/db/schema"
import type { db } from "@/db/connection"

type Exec = Pick<typeof db, `select`>

/** #EXP-3000 (merge-train.json `approval`): what a new base does to a PR's
 *  approval. It was given for the diff against the old one, so it goes,
 *  unless the PR only follows its stack parent: that very PR landed on the new
 *  base, with the head it had at the
 *  approval (what the train composed, what the forge recorded). Read by row, never by branch
 *  name (names are used again). Call it BEFORE the new base is stored. */
export async function approvalAfterRetarget(
  exec: Exec,
  pullRequestId: string,
  base: string
): Promise<{ mergeApprovedAt?: null; mergeApprovedHead?: null; mergeApprovedParentHead?: null }> {
  const parent = alias(pullRequests, `parent`)
  const [row] = await exec
    .select({ parentHead: pullRequests.mergeApprovedParentHead, state: parent.state, base: parent.base, composed: parent.mergeHeadSha, headSha: parent.headSha })
    .from(pullRequests)
    .innerJoin(parent, eq(parent.id, pullRequests.basePullRequestId))
    .where(eq(pullRequests.id, pullRequestId))
    .limit(1)
  const landed = [row?.composed, row?.headSha].filter((sha) => sha != null)
  if (row?.parentHead && row.state === `merged` && row.base === base && landed.length > 0 && landed.every((sha) => sha === row.parentHead)) return {}
  return { mergeApprovedAt: null, mergeApprovedHead: null, mergeApprovedParentHead: null }
}
