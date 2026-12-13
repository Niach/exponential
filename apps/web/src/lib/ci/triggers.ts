// #EXP-1617: forge events → our CI runs. A push plans `push` (a branch),
// `tag` (a tag) or `merge_train` (a train ref); a pull request opened,
// pushed or reopened plans `pull_request` on its base. A PR from a fork
// plans to the spec's `fork` skip: its checks say so and nothing runs.
// Every repository row of the full name (several teams may connect one)
// gets its own run. Fire and forget: a webhook answers before the forge
// read of `.exponential/ci.json`.

import { and, desc, eq, inArray } from "drizzle-orm"
import { db } from "@/db/connection"
import { ciRuns, pullRequests, repositories } from "@/db/schema"
import { LIVE_PR_STATES } from "@/lib/pr-merge-guard"
import { isTrainBranch } from "@/lib/merge-train/commit-checks"
import { startRun } from "@/lib/ci/runs"

const pending = new Set<Promise<unknown>>()

function fire(work: Promise<unknown>): void {
  const tracked = work.catch((err) => console.error(`[ci] trigger failed`, err)).finally(() => pending.delete(tracked))
  pending.add(tracked)
}

/** Tests: resolves once every fired trigger finished. */
export async function drainCiTriggers(): Promise<void> {
  while (pending.size > 0) await Promise.all([...pending])
}

async function repoIds(fullName: string): Promise<string[]> {
  const rows = await db.select({ id: repositories.id }).from(repositories).where(eq(repositories.fullName, fullName))
  return rows.map((row) => row.id)
}

/** How long a trigger waits for the PR row its own delivery adopts. */
export const PR_ROW_WAIT_MS = 3_000

const ZERO_SHA = /^0+$/

export function onForgePush(args: { fullName: string; ref: string; sha: string | null; deleted: boolean; title?: string | null }): void {
  if (args.deleted || !args.sha || ZERO_SHA.test(args.sha)) return
  const branch = args.ref.startsWith(`refs/heads/`) ? args.ref.slice(`refs/heads/`.length) : null
  const tag = args.ref.startsWith(`refs/tags/`) ? args.ref.slice(`refs/tags/`.length) : null
  if (!branch && !tag) return
  fire(
    (async () => {
      for (const repositoryId of await repoIds(args.fullName)) {
        await startRun({
          repositoryId,
          sha: args.sha!,
          trigger: tag ? `tag` : isTrainBranch(branch) ? `merge_train` : `push`,
          ref: tag ?? branch,
          title: args.title ?? null,
        })
      }
    })()
  )
}

export function onForgePullRequest(args: {
  fullName: string
  number: number
  headSha: string
  headRef: string | null
  base: string
  fork: boolean
}): void {
  fire(
    (async () => {
      for (const repositoryId of await repoIds(args.fullName)) {
        const find = () =>
          db
            .select({ id: pullRequests.id })
            .from(pullRequests)
            .where(and(eq(pullRequests.repositoryId, repositoryId), eq(pullRequests.number, args.number)))
            .limit(1)
        // An out-of-band PR's row is adopted by the same delivery: give it a moment.
        let [pr] = await find()
        if (!pr) {
          await new Promise((resolve) => setTimeout(resolve, PR_ROW_WAIT_MS))
          ;[pr] = await find()
        }
        await startRun({
          repositoryId,
          sha: args.headSha,
          trigger: `pull_request`,
          ref: args.headRef,
          base: args.base,
          pullRequestId: pr?.id ?? null,
          fork: args.fork,
        })
      }
    })()
  )
}

// ── eCode's own forge (#EXP-1616): our bus instead of webhooks ───────────

/** A push to an ecode repo: `push` on the branch, and `pull_request` for
 *  every live PR whose head it is. A train ref is not planned here: the
 *  merge train's own dispatch starts its `merge_train` run. Never a fork. */
export function onEcodePush(args: { repositoryId: string; branch: string; sha: string }): void {
  if (isTrainBranch(args.branch) || ZERO_SHA.test(args.sha)) return
  fire(
    (async () => {
      await startRun({ repositoryId: args.repositoryId, sha: args.sha, trigger: `push`, ref: args.branch })
      const prs = await db
        .select({ id: pullRequests.id, base: pullRequests.base })
        .from(pullRequests)
        .where(
          and(
            eq(pullRequests.repositoryId, args.repositoryId),
            eq(pullRequests.head, args.branch),
            inArray(pullRequests.state, [...LIVE_PR_STATES])
          )
        )
      for (const pr of prs) {
        await startRun({
          repositoryId: args.repositoryId,
          sha: args.sha,
          trigger: `pull_request`,
          ref: args.branch,
          base: pr.base,
          pullRequestId: pr.id,
          fork: false,
        })
      }
    })()
  )
}

/** A PR opened on an ecode repo (its row exists): `pull_request` at its head. */
export function onEcodePullRequestOpened(args: { repositoryId: string; number: number; head: string; base: string; sha: string }): void {
  fire(
    (async () => {
      const [pr] = await db
        .select({ id: pullRequests.id })
        .from(pullRequests)
        .where(and(eq(pullRequests.repositoryId, args.repositoryId), eq(pullRequests.number, args.number)))
        .limit(1)
      await startRun({
        repositoryId: args.repositoryId,
        sha: args.sha,
        trigger: `pull_request`,
        ref: args.head,
        base: args.base,
        pullRequestId: pr?.id ?? null,
        fork: false,
      })
    })()
  )
}

/** #FEED-307 follow-up (merge-train sweep 2026-12-13): a retarget voids the
 *  required runs that started before it (`baseChecks`), but nothing re-ran
 *  them: a green PR whose stack parent landed (EXP-324's retarget) or one
 *  retargeted by hand waited `checks` for ever. So a live PR whose base
 *  changed gets its `pull_request` run again at its newest planned head, on
 *  the new base (`rerunOf` passes the one-run-per-commit rule). A run already
 *  planned since the change is enough. */
export function onPullRequestRetargeted(args: { pullRequestId: string }): void {
  fire(
    (async () => {
      const [pr] = await db
        .select({ repositoryId: pullRequests.repositoryId, base: pullRequests.base, state: pullRequests.state, changedAt: pullRequests.mergeBaseChangedAt })
        .from(pullRequests)
        .where(eq(pullRequests.id, args.pullRequestId))
        .limit(1)
      if (!pr || !pr.changedAt || !(LIVE_PR_STATES as readonly string[]).includes(pr.state)) return
      const [last] = await db
        .select({ id: ciRuns.id, sha: ciRuns.sha, ref: ciRuns.ref, title: ciRuns.title, createdAt: ciRuns.createdAt })
        .from(ciRuns)
        .where(and(eq(ciRuns.pullRequestId, args.pullRequestId), eq(ciRuns.trigger, `pull_request`)))
        .orderBy(desc(ciRuns.createdAt))
        .limit(1)
      if (!last || last.createdAt >= pr.changedAt) return
      await startRun({
        repositoryId: pr.repositoryId,
        sha: last.sha,
        trigger: `pull_request`,
        ref: last.ref,
        base: pr.base,
        pullRequestId: args.pullRequestId,
        fork: false,
        rerunOf: last.id,
        title: last.title,
      })
    })()
  )
}
