import { and, eq, inArray, isNull, ne } from "drizzle-orm"
import { endSessionLabel } from "@exp/eagent/copy"
import { pullRequests, sessions, sessionWatches, type Session } from "@/db/schema"
import { LIVE_PR_STATES } from "@/lib/pr-merge-guard"
import { lockSessionRows } from "@/lib/sessions/locks"
import { insertMessage, postAgentMessage } from "@/lib/sessions/messages"
import type { Db, Tx } from "@/lib/sessions/tx"
import { syncWatching } from "@/lib/sessions/watches"

// #EXP-2581 (packages/eagent fixtures/tree.json PARK): a session's OWN End
// while pull requests it opened are still open does not end it. It stays
// live (no kill: its turn simply finishes, the agent keeps its context),
// waits on each PR's CI and close, and its live parent hears one waking
// line. CI settling, a train bounce and the merge or close wake it in place;
// its next End with no open PR ends it. A person's End, a parent's End over
// its subtree and an End by another session always end (lifecycle.ts).

/** eagent rules `copy` (drift-gated by eagent-spec.test.ts). */
export const PARK_COPY = {
  parked: (session: string, prs: string) =>
    `${session} parked: its pull request ${prs} is open. CI, a bounce and its merge wake it in place; it reports when it ends.`,
  parkedSelf: (prs: string) =>
    `Parked, not ended: your pull request ${prs} is still open. CI, a bounce and its merge or close wake you here with this context; end again once it merged or closed (close it first to end now).`,
  watchChecks: (number: number) => `CI #${number}`,
  watchClosed: (number: number) => `#${number}`,
} as const

export interface Parked {
  /** The open PRs' numbers. */
  numbers: number[]
  warning: string
}

/** Parks `session` (inside the End's transaction, before anything ends) when
 *  it still has open pull requests; null = none, the End goes on. `closing`
 *  = its summary when it may be posted (plaintext into a keyless tree, or a
 *  sealed body): the session's own chat says it, nothing reports it. */
export async function parkOnOpenPullRequests(tx: Tx, session: Session, closing: string | null): Promise<Parked | null> {
  const open = await tx
    .select({ id: pullRequests.id, number: pullRequests.number })
    .from(pullRequests)
    .where(and(eq(pullRequests.sessionId, session.id), inArray(pullRequests.state, [...LIVE_PR_STATES])))
    .orderBy(pullRequests.number)
  if (open.length === 0) return null
  await lockSessionRows(tx, [session.id, session.parentId])
  if (closing) await postAgentMessage(tx, session, closing)
  await tx
    .insert(sessionWatches)
    .values(
      open.flatMap((pr) => [
        { sessionId: session.id, kind: `pr_checks` as const, subjectId: pr.id, label: PARK_COPY.watchChecks(pr.number) },
        { sessionId: session.id, kind: `pr_closed` as const, subjectId: pr.id, label: PARK_COPY.watchClosed(pr.number) },
      ])
    )
    .onConflictDoNothing()
  await syncWatching(tx, [session.id])
  await tx.update(sessions).set({ updatedAt: new Date() }).where(eq(sessions.id, session.id))
  const prs = open.map((pr) => `#${pr.number}`).join(`, `)
  if (session.parentId) {
    const [parent] = await tx
      .select({ status: sessions.status })
      .from(sessions)
      .where(eq(sessions.id, session.parentId))
      .limit(1)
    if (parent && parent.status !== `ended`) {
      // A WAKING server line (legal plaintext in a keyed tree: no summary in it).
      await insertMessage(tx, session.parentId, {
        authorKind: `system`,
        body: PARK_COPY.parked(endSessionLabel(session.id, session.title), prs),
        consumedAt: null,
      })
    }
  }
  return { numbers: open.map((pr) => pr.number), warning: PARK_COPY.parkedSelf(prs) }
}

/** #FEED-359 (eagent tree.json): a CHILD whose process went away (a device
 *  `ended` report with no `endReason`) while it still holds work, a pull
 *  request it opened still open or a live child of its own (not a
 *  subagent), is never ended by that report: it idles like a lost process,
 *  resumable in place. Its parked state (#EXP-2581) is one such case: a
 *  device that tears the run down after the park (or drops a row it briefly
 *  could not see) no longer ends it for real. */
export async function holdsWork(db: Db, session: Pick<Session, `id` | `parentId` | `agentId` | `subagentKey`>): Promise<boolean> {
  if (session.parentId === null || session.agentId !== null || session.subagentKey !== null) return false
  const [pr] = await db
    .select({ id: pullRequests.id })
    .from(pullRequests)
    .where(and(eq(pullRequests.sessionId, session.id), inArray(pullRequests.state, [...LIVE_PR_STATES])))
    .limit(1)
  if (pr) return true
  const [kid] = await db
    .select({ id: sessions.id })
    .from(sessions)
    .where(and(eq(sessions.parentId, session.id), ne(sessions.status, `ended`), isNull(sessions.subagentKey)))
    .limit(1)
  return !!kid
}
