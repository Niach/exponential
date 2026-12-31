import { z } from "zod"
import { TRPCError } from "@trpc/server"
import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { assertSignedIn, isApiKeySession } from "@/lib/auth/api-key-kind"
import { pullRequests, teams } from "@/db/schema"
import { router, authedProcedure } from "@/lib/trpc"
import { assertTeamMember, assertTeamOwner } from "@/lib/team-membership"
import { closePullRequestTx, reviewPullRequestFiles, setPullRequestFileViewed } from "@/lib/pull-requests"

const uuid = z.string().uuid()
const fullSha = z.string().regex(/^[0-9a-f]{40}([0-9a-f]{24})?$/)

// EXP-1291: the PR model (`pull_requests` + `pull_request_issues`, synced).
// PR state is written by `pr_open`, the merge train (EXP-1709, the only
// merge), retarget and the GitHub webhook/poller; people act on a PR through
// these. Refusals THROW (the toast).
export const pullRequestsRouter = router({
  /** EXP-1709: a person's Merge (approval mode's Needs approval) queues the
   *  PR; it never merges directly. `stack` = the stack confirm: the PR and
   *  every PR beneath it (#FEED-307: never one above it). `headSha` = the
   *  commit the person looked at: the full sha; another newest one is refused
   *  (#EXP-3000). `heads` = the same per PR of the stack, by id.
   *  Where a person approves, an API key (an agent's too) never does. */
  merge: authedProcedure
    .input(z.object({ pullRequestId: uuid, stack: z.boolean().optional(), headSha: fullSha.optional(), heads: z.record(uuid, fullSha).optional() }))
    .mutation(
      async ({
        ctx,
        input,
      }): Promise<{ merged: boolean; queued?: boolean; error?: string; txid?: number }> => {
        const pr = await prTeam(input.pullRequestId)
        await assertTeamMember(ctx.session.user.id, pr.teamId)
        if (pr.mergeMode === `approval`) await assertSignedIn(ctx.db, ctx.session, `pullRequests.merge`)
        const { approvePullRequest } = await import(`@/lib/merge-train/worker`)
        await approvePullRequest(input.pullRequestId, {
          stack: input.stack === true,
          headSha: input.headSha,
          heads: input.heads,
          // Check rows of the older commit go, so the next look is at this one.
          onMoved: async (id, headSha) => {
            const { repairPullRequestChecks } = await import(`@/lib/integrations/pr-checks`)
            await repairPullRequestChecks(id, Date.now(), { headSha })
          },
        })
        return { merged: false, queued: true }
      }
    ),

  /** EXP-1709 (merge-train.json `menu`): an owner's Merge now: next, alone,
   *  untested (a stack member lands its whole stack). #EXP-2860: an API key's
   *  is a session's where the default branch is protected. */
  mergeNow: authedProcedure.input(z.object({ pullRequestId: uuid })).mutation(async ({ ctx, input }) => {
    const pr = await prTeam(input.pullRequestId)
    await assertTeamOwner(ctx.session.user.id, pr.teamId)
    const { mergeNowPullRequest } = await import(`@/lib/merge-train/worker`)
    // #FEED-293: the force is recorded (who, which checks were red).
    const now = await mergeNowPullRequest(input.pullRequestId, { by: ctx.session.user.id, stack: true, viaKey: await isApiKeySession(ctx.db, ctx.session) })
    return { ok: true as const, refused: now.refused }
  }),

  /** #EXP-2994 (pr-checks.json FIRST): an owner puts its waiting checks before
   *  everything else that waits (`first: false` ends it). */
  runFirst: authedProcedure.input(z.object({ pullRequestId: uuid, first: z.boolean() })).mutation(async ({ ctx, input }) => {
    const pr = await prTeam(input.pullRequestId)
    await assertTeamOwner(ctx.session.user.id, pr.teamId)
    const { setChecksFirst } = await import(`@/lib/ci/first`)
    return { ok: true as const, ...(await setChecksFirst(input.pullRequestId, input.first, ctx.session.user.id)) }
  }),

  /** EXP-1709: a member's Hold auto-merge (`hold: true`) or Resume
   *  auto-merge / Needs you Retry (`hold: false`). */
  hold: authedProcedure
    .input(z.object({ pullRequestId: uuid, hold: z.boolean() }))
    .mutation(async ({ ctx, input }) => {
      const pr = await prTeam(input.pullRequestId)
      await assertTeamMember(ctx.session.user.id, pr.teamId)
      const { holdPullRequest, resumePullRequest } = await import(`@/lib/merge-train/worker`)
      await (input.hold ? holdPullRequest : resumePullRequest)(input.pullRequestId)
      return { ok: true as const }
    }),

  close: authedProcedure
    .input(z.object({ pullRequestId: uuid }))
    .mutation(async ({ ctx, input }): Promise<{ txid?: number }> =>
      closePullRequestTx({ userId: ctx.session.user.id, pullRequestId: input.pullRequestId })
    ),

  /** The PR's changed files (the Guide's Changes rows), with the caller's
   *  own viewed marks; `headSha` = the commit they are of, what an approval
   *  names (#EXP-3000). */
  files: authedProcedure
    .input(z.object({ pullRequestId: uuid }))
    .query(({ ctx, input }) =>
      reviewPullRequestFiles({ userId: ctx.session.user.id, pullRequestId: input.pullRequestId })
    ),

  /** #EXP-2975: the caller's private viewed mark on one file's patch
   *  (`viewKey` off `files`). It never touches the PR. */
  setFileViewed: authedProcedure
    .input(z.object({ pullRequestId: uuid, viewKey: z.string().regex(/^[0-9a-f]{64}$/), viewed: z.boolean() }))
    .mutation(async ({ ctx, input }) => {
      await setPullRequestFileViewed({ userId: ctx.session.user.id, ...input })
      return { ok: true as const }
    }),
})

async function prTeam(pullRequestId: string): Promise<{ teamId: string; mergeMode: string }> {
  const [pr] = await db.select({ teamId: pullRequests.teamId, mergeMode: teams.mergeMode }).from(pullRequests).innerJoin(teams, eq(teams.id, pullRequests.teamId)).where(eq(pullRequests.id, pullRequestId)).limit(1)
  if (!pr) throw new TRPCError({ code: `NOT_FOUND`, message: `Pull request not found` })
  return pr
}
