// #EXP-2765 (merge-train.json HELD CARD): a PR waiting for a person is a
// server-posted QUESTION CARD in its owning session, never a Needs you PR
// row. Posted with the `held` step, reconciled by the watchdog's minute so
// it never drops off, withdrawn once the PR no longer waits, and the answer
// acts on the PR (Resume, Merge now, Close; Keep holding and free text keep
// the hold, the text reaching the session like any answer).
import { TRPCError } from "@trpc/server"
import { and, desc, eq, gt, inArray, lte, max, or, sql } from "drizzle-orm"
import type { MessageCard } from "@exp/db-schema/domain"
import {
  HELD_CARD_COPY,
  heldCard,
  heldCardAction,
  heldCardDue,
  heldCardReason,
  heldCardTarget,
  heldCardVerdict,
  offlineSince,
  type HeldCardAction,
  type HeldCardReason,
  type PrMergeState,
  type HoldReason,
} from "@exp/domain-contract/merge-train"
import { cardState, withdrawnCard } from "@exp/domain-contract/waiting-cards"
import { db } from "@/db/connection"
import { devices, messages, pullRequests, sessions, teamMembers } from "@/db/schema"
import { deviceRowIsOnline } from "@/lib/steer-devices"
import { insertMessage, messageWithSession } from "@/lib/sessions/messages"
import { stampAnsweredCardInTx } from "@/lib/sessions/answer"
import type { Tx } from "@/lib/sessions/tx"
import { generateTxId } from "@/lib/trpc"
import { assistantConversation } from "./messages"

type PrRow = typeof pullRequests.$inferSelect

/** The clear sidecar a held card carries (passthrough in messages.card). */
export function heldCardPullRequestId(card: unknown): string | null {
  const c = card as { kind?: unknown; pullRequestId?: unknown } | null
  return c && c.kind === `question` && typeof c.pullRequestId === `string` ? c.pullRequestId : null
}

/** How far back a written PR is re-read for a card to withdraw. */
const RECENT_MS = 15 * 60_000

const fill = (text: string, number: number) => text.replace(`{number}`, String(number))

async function sessionRow(tx: Tx, id: string | null) {
  if (!id) return null
  const [row] = await tx
    .select({ id: sessions.id, rootId: sessions.rootId, teamId: sessions.teamId, shared: sessions.shared, userId: sessions.userId, status: sessions.status, deviceId: sessions.deviceId })
    .from(sessions)
    .where(eq(sessions.id, id))
    .limit(1)
  return row ?? null
}

/** The trees a PR's held cards can sit in: its chat's and the starter's
 *  Assistant's (indexed `root_id`, never a team-wide scan). */
async function cardRoots(tx: Tx, pr: Pick<PrRow, `teamId` | `rootSessionId`>): Promise<{ roots: string[]; assistant: string | null }> {
  const root = await sessionRow(tx, pr.rootSessionId)
  const assistant = root ? await assistantConversation(tx, pr.teamId, root.userId) : null
  return { roots: [...new Set([root?.rootId, assistant].filter((id): id is string => !!id))], assistant }
}

async function heldCards(tx: Tx, prId: string, roots: string[]) {
  if (roots.length === 0) return []
  return tx
    .select({ ...messageWithSession() })
    .from(messages)
    .where(
      and(
        inArray(messages.rootId, roots),
        sql`${messages.card}->>'kind' = 'question'`,
        sql`${messages.card}->>'pullRequestId' = ${prId}`
      )
    )
    .orderBy(desc(messages.createdAt), desc(messages.id))
}

/** Withdraw every still-waiting held card of `prId` (waiting-cards.json
 *  WITHDRAW): it leaves Needs you and the band; no device delivers it. */
export async function withdrawHeldCardsInTx(tx: Tx, prId: string, reason: string, roots?: string[]): Promise<number> {
  const [pr] = await tx.select({ teamId: pullRequests.teamId, rootSessionId: pullRequests.rootSessionId }).from(pullRequests).where(eq(pullRequests.id, prId)).limit(1)
  const where = roots ?? (pr ? (await cardRoots(tx, pr)).roots : [])
  let withdrawn = 0
  for (const row of await heldCards(tx, prId, where)) {
    if (row.answeredAt || !row.sessionId || cardState(row.card, null) !== `waiting`) continue
    const card = withdrawnCard(row.card as MessageCard & { kind: string }, reason) as unknown as MessageCard
    if (await stampAnsweredCardInTx(tx, row.id, row.sessionId, card, null)) {
      await tx.update(messages).set({ consumedAt: new Date() }).where(eq(messages.id, row.id))
      withdrawn++
    }
  }
  return withdrawn
}

export interface PostedHeldCard {
  messageId: string
  sessionId: string
  card: Extract<MessageCard, { kind: `question` }>
}

/** Post THE held card of `pr` (`reason`) into its owning session, replacing
 *  a waiting one. null = no live session to hold it (the PR pages still
 *  show the PR). The caller pushes it after commit (`notifyHeldCard`). */
export async function postHeldCardInTx(
  tx: Tx,
  pr: Pick<PrRow, `id` | `number` | `title` | `teamId` | `sessionId` | `rootSessionId`>,
  reason: HeldCardReason,
  note: string | null
): Promise<PostedHeldCard | null> {
  const opener = await sessionRow(tx, pr.sessionId)
  const root = await sessionRow(tx, pr.rootSessionId)
  const { roots, assistant } = await cardRoots(tx, pr)
  const targetId = heldCardTarget({
    opener: opener ? { id: opener.id, ended: opener.status === `ended` } : null,
    root: root ? { id: root.id, ended: root.status === `ended` } : null,
    assistant,
  })
  const target = targetId ? (targetId === opener?.id ? opener : targetId === root?.id ? root : await sessionRow(tx, targetId)) : null
  if (!target) return null
  await withdrawHeldCardsInTx(tx, pr.id, fill(HELD_CARD_COPY.withdrawn.gone, pr.number), [...new Set([...roots, target.rootId])])
  await generateTxId(tx)
  const card = heldCard({ pullRequestId: pr.id, number: pr.number, title: pr.title ?? `#${pr.number}`, reason, note }) as unknown as Extract<
    MessageCard,
    { kind: `question` }
  >
  const messageId = await insertMessage(tx, target, { authorKind: `agent`, body: ``, card })
  await tx.update(sessions).set({ needsInput: true, updatedAt: new Date() }).where(eq(sessions.id, target.id))
  return { messageId, sessionId: target.id, card }
}

/** The phone push of a posted held card, like an agent's ask. */
export function notifyHeldCard(posted: PostedHeldCard | null): void {
  if (!posted) return
  void import(`@/lib/integrations/notifications`)
    .then((m) => m.notifySessionAsk({ sessionId: posted.sessionId, messageId: posted.messageId, card: posted.card }))
    .catch((err) => console.error(`[held-card] push failed`, err))
}

/** The note of the PR's newest held card (the holder's words survive a re-ask). */
async function latestNote(tx: Tx, prId: string, roots: string[]): Promise<string | null> {
  const [row] = await heldCards(tx, prId, roots)
  const note = (row?.card as { holdNote?: unknown } | null)?.holdNote
  return typeof note === `string` && note.trim() ? note : null
}

/** An agent's `pr update {hold: true, note}`: the card carries its words
 *  (a new note on an already-held PR replaces the waiting card). */
export async function heldCardForNote(prId: string, note: string): Promise<void> {
  const posted = await db.transaction(async (tx) => {
    const [pr] = await tx.select().from(pullRequests).where(eq(pullRequests.id, prId)).limit(1).for(`update`)
    if (!pr || pr.state !== `open` || pr.mergeState !== `held` || pr.mergeHold !== `person`) return null
    return postHeldCardInTx(tx, pr, `person`, note)
  })
  notifyHeldCard(posted)
}

async function deviceOfflineSince(tx: Tx, pr: PrRow, now: Date): Promise<string | null> {
  const opener = (await sessionRow(tx, pr.sessionId)) ?? (await sessionRow(tx, pr.rootSessionId))
  if (!opener?.deviceId) return offlineSince({ opener: false, device: null, updatedAt: pr.updatedAt.toISOString() })
  const [row] = await tx
    .select({ lastSeenAt: max(devices.lastSeenAt) })
    .from(devices)
    .where(eq(devices.deviceId, opener.deviceId))
  const seen = row?.lastSeenAt ? new Date(row.lastSeenAt) : null
  return offlineSince({
    opener: true,
    device: seen ? { online: deviceRowIsOnline(seen, now), lastSeenAt: seen.toISOString() } : null,
    updatedAt: pr.updatedAt.toISOString(),
  })
}

/** Why `pr` waits for a person now, or null. */
export async function heldReasonOf(tx: Tx, pr: PrRow, now: Date): Promise<HeldCardReason | null> {
  if (pr.state !== `open`) return null
  const state = pr.mergeState as PrMergeState
  if (state !== `held` && state !== `conflict` && state !== `failing`) return null
  return heldCardReason({
    number: pr.number,
    state,
    holdReason: (pr.mergeHold as HoldReason | null) ?? null,
    deviceOfflineSince: state === `held` ? null : await deviceOfflineSince(tx, pr, now),
    now: now.toISOString(),
  })
}

/** The watchdog's minute: every live PR that waits for a person has its
 *  card, every card whose PR no longer waits is withdrawn. → cards posted. */
export async function reconcileHeldCards(now: Date = new Date(), opts: { teamIds?: readonly string[] } = {}): Promise<number> {
  // The PRs that may wait (held, conflict, failing) + the PRs written in
  // the last minutes (merged, closed, resumed: a waiting card withdraws).
  const recent = new Date(now.getTime() - RECENT_MS)
  const candidates = await db
    .select({ id: pullRequests.id })
    .from(pullRequests)
    .where(
      and(
        or(
          and(eq(pullRequests.state, `open`), inArray(pullRequests.mergeState, [`held`, `conflict`, `failing`])),
          and(gt(pullRequests.updatedAt, recent), lte(pullRequests.updatedAt, now))
        ),
        opts.teamIds ? inArray(pullRequests.teamId, [...opts.teamIds]) : undefined
      )
    )
  const ids = [...new Set(candidates.map((r) => r.id))]
  let posted = 0
  for (const id of ids) {
    try {
      const result = await db.transaction(async (tx) => {
        const [pr] = await tx.select().from(pullRequests).where(eq(pullRequests.id, id)).limit(1).for(`update`)
        if (!pr) return null
        const reason = await heldReasonOf(tx, pr, now)
        const { roots } = await cardRoots(tx, pr)
        const [latest] = await heldCards(tx, pr.id, roots)
        const session = latest?.sessionId ? await sessionRow(tx, latest.sessionId) : null
        const card = latest?.card as (MessageCard & { answeredBy?: string | null; answer?: string | null; answers?: string[] | null; dismissed?: boolean }) | null
        const due = heldCardDue({
          needs: reason !== null,
          now: now.toISOString(),
          latest: latest
            ? {
                waiting: !latest.answeredAt && cardState(latest.card, null) === `waiting`,
                sessionEnded: session?.status === `ended`,
                answeredAt: latest.answeredAt ? new Date(latest.answeredAt).toISOString() : null,
                // An expiry stamps a dismiss nobody made; a device's write-back
                // (`resolveCard`) names no person but is one.
                byPerson: typeof card?.answeredBy === `string` || card?.dismissed !== true,
                action: latest.answeredAt ? heldCardAction({ answers: card?.answers, answer: card?.answer, dismissed: card?.dismissed === true }) : null,
              }
            : null,
        })
        if (due === `withdraw`) {
          const why = pr.state === `merged` ? HELD_CARD_COPY.withdrawn.merged : pr.state === `closed` ? HELD_CARD_COPY.withdrawn.closed : pr.mergeState === `held` ? HELD_CARD_COPY.withdrawn.gone : HELD_CARD_COPY.withdrawn.resumed
          await withdrawHeldCardsInTx(tx, pr.id, fill(why, pr.number), roots)
          return null
        }
        if ((due === `post` || due === `replace`) && reason) {
          return postHeldCardInTx(tx, pr, reason, reason === `person` ? await latestNote(tx, pr.id, roots) : null)
        }
        return null
      })
      if (result) {
        posted++
        notifyHeldCard(result)
      }
    } catch (err) {
      console.error(`[held-card] reconcile ${id} failed`, err)
    }
  }
  return posted
}

/** A held card's answer, BEFORE it is stamped: refuse what may not happen
 *  (a session's answer, a member's Merge now; throws, the card stays). →
 *  the action to perform once stamped; null = not a held card. */
export async function verifyHeldCardAnswer(args: {
  card: unknown
  input: { answers?: unknown; answer?: string | null; dismissed?: boolean | null }
  /** The person answering; null = a session over the bus. */
  userId: string | null
}): Promise<{ pullRequestId: string; action: HeldCardAction } | null> {
  const prId = heldCardPullRequestId(args.card)
  if (!prId) return null
  const answers = Array.isArray(args.input.answers) ? (args.input.answers as unknown[]).filter((a): a is string => typeof a === `string`) : null
  const action = heldCardAction({ answers, answer: args.input.answer, dismissed: args.input.dismissed })
  const [pr] = await db.select({ teamId: pullRequests.teamId }).from(pullRequests).where(eq(pullRequests.id, prId)).limit(1)
  const owner = args.userId && pr ? await isOwner(args.userId, pr.teamId) : false
  const verdict = heldCardVerdict({ action, owner, bySession: args.userId === null })
  if (verdict) throw new TRPCError({ code: `FORBIDDEN`, message: HELD_CARD_COPY.refusals[verdict] })
  return { pullRequestId: prId, action }
}

/** A stamped held card's pick, done to its PR (Resume, Merge now, Close;
 *  Keep holding, free text and a dismiss keep the hold). Its leaving the
 *  hold withdraws nothing it answered; a failure is the toast and the
 *  watchdog asks again after `settleMinutes`. */
export async function performHeldCardAnswer(verified: { pullRequestId: string; action: HeldCardAction } | null, userId: string): Promise<void> {
  if (!verified) return
  const [pr] = await db.select({ id: pullRequests.id, state: pullRequests.state }).from(pullRequests).where(eq(pullRequests.id, verified.pullRequestId)).limit(1)
  // A PR already merged or closed: the answer only closed the card.
  if (!pr || pr.state !== `open`) return
  const train = await import(`@/lib/merge-train/worker`)
  if (verified.action === `resume`) await train.resumePullRequest(pr.id)
  else if (verified.action === `merge-now`) {
    const now = await train.mergeNowPullRequest(pr.id, { by: userId, stack: true })
    if (now.refused) throw new TRPCError({ code: `PRECONDITION_FAILED`, message: now.refused })
  } else if (verified.action === `close-pr`) {
    const { closePullRequestTx } = await import(`@/lib/pull-requests`)
    await closePullRequestTx({ userId, pullRequestId: pr.id })
  }
}

async function isOwner(userId: string, teamId: string): Promise<boolean> {
  const [row] = await db
    .select({ role: teamMembers.role })
    .from(teamMembers)
    .where(and(eq(teamMembers.userId, userId), eq(teamMembers.teamId, teamId)))
    .limit(1)
  return row?.role === `owner`
}
