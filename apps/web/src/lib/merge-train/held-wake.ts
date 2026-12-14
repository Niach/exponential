// merge-train.json HELD WAKE: a PR that waits (a Hold, held by the limits, a
// conflict/failing whose device is offline) wakes an AGENT, never a person:
// its opener, else the root, else the starter's Assistant. The `held` step
// posts the first line itself (`postPrMerge`); the watchdog's minute wakes
// again when no live session has it, and withdraws the #EXP-2765 cards.
import { and, desc, eq, gt, inArray, isNull, max, or, sql } from "drizzle-orm"
import type { MessageCard } from "@exp/db-schema/domain"
import {
  HELD_WAKE,
  heldWakeDue,
  heldWakeTarget,
  heldWakeText,
  offlineSince,
  prWaitReason,
  type HoldReason,
  type PrMergeState,
  type PrWaitReason,
} from "@exp/domain-contract/merge-train"
import { cardState, withdrawnCard } from "@exp/domain-contract/waiting-cards"
import { db } from "@/db/connection"
import { devices, messages, pullRequests, sessions } from "@/db/schema"
import { deviceRowIsOnline } from "@/lib/steer-devices"
import { insertMessage, messageWithSession } from "@/lib/sessions/messages"
import { stampAnsweredCardInTx } from "@/lib/sessions/answer"
import type { Tx } from "@/lib/sessions/tx"
import { generateTxId } from "@/lib/trpc"
import { assistantConversation, supersedePrMerge } from "./messages"

type PrRow = typeof pullRequests.$inferSelect

/** How far back a written PR is re-read for a card to withdraw. */
const RECENT_MS = 15 * 60_000

async function sessionRow(tx: Tx, id: string | null) {
  if (!id) return null
  const [row] = await tx
    .select({ id: sessions.id, rootId: sessions.rootId, teamId: sessions.teamId, shared: sessions.shared, userId: sessions.userId, status: sessions.status, deviceId: sessions.deviceId })
    .from(sessions)
    .where(eq(sessions.id, id))
    .limit(1)
  return row ?? null
}
type SessionRow = NonNullable<Awaited<ReturnType<typeof sessionRow>>>

/** The device's last heartbeat, null = no device or never seen. */
async function deviceSeen(tx: Tx, deviceId: string | null): Promise<Date | null> {
  if (!deviceId) return null
  const [row] = await tx.select({ lastSeenAt: max(devices.lastSeenAt) }).from(devices).where(eq(devices.deviceId, deviceId))
  return row?.lastSeenAt ? new Date(row.lastSeenAt) : null
}

/** Withdraw every still-waiting held question card of `pr` (posted before
 *  HELD WAKE): it leaves Needs you. → how many. */
async function withdrawHeldCards(tx: Tx, pr: PrRow, roots: string[]): Promise<number> {
  if (roots.length === 0) return 0
  const rows = await tx
    .select({ ...messageWithSession() })
    .from(messages)
    .where(
      and(
        inArray(messages.rootId, roots),
        isNull(messages.answeredAt),
        sql`${messages.card}->>'kind' = 'question'`,
        sql`${messages.card}->>'pullRequestId' = ${pr.id}`
      )
    )
  let withdrawn = 0
  for (const row of rows) {
    if (!row.sessionId || cardState(row.card, null) !== `waiting`) continue
    const reason = HELD_WAKE.withdrawn.replace(`{number}`, String(pr.number))
    const card = withdrawnCard(row.card as MessageCard & { kind: string }, reason) as unknown as MessageCard
    if (await stampAnsweredCardInTx(tx, row.id, row.sessionId, card, null)) {
      await tx.update(messages).set({ consumedAt: new Date() }).where(eq(messages.id, row.id))
      withdrawn++
    }
  }
  return withdrawn
}

/** Why `pr` waits for someone to act now, or null. */
async function waitReasonOf(tx: Tx, pr: PrRow, opener: SessionRow | null, now: Date): Promise<PrWaitReason | null> {
  if (pr.state !== `open`) return null
  const state = pr.mergeState as PrMergeState
  if (state !== `held` && state !== `conflict` && state !== `failing`) return null
  let since: string | null = null
  if (state !== `held`) {
    const seen = await deviceSeen(tx, opener?.deviceId ?? null)
    since = offlineSince({
      opener: !!opener?.deviceId,
      device: seen ? { online: deviceRowIsOnline(seen, now), lastSeenAt: seen.toISOString() } : null,
      updatedAt: pr.updatedAt.toISOString(),
    })
  }
  return prWaitReason({ number: pr.number, state, holdReason: (pr.mergeHold as HoldReason | null) ?? null, deviceOfflineSince: since, now: now.toISOString() })
}

async function reconcileOne(tx: Tx, id: string, now: Date): Promise<boolean> {
  const [pr] = await tx.select().from(pullRequests).where(eq(pullRequests.id, id)).limit(1).for(`update`)
  if (!pr) return false
  const opener = await sessionRow(tx, pr.sessionId)
  const root = await sessionRow(tx, pr.rootSessionId)
  const assistant = root ? await sessionRow(tx, await assistantConversation(tx, pr.teamId, root.userId)) : null
  // Its chat's tree and the Assistant's (indexed `root_id`, never team-wide).
  const roots = [...new Set([opener?.rootId, root?.rootId, assistant?.rootId].filter((r): r is string => !!r))]
  if (roots.length === 0) return false
  const withdrawn = await withdrawHeldCards(tx, pr, roots)
  const reason = await waitReasonOf(tx, pr, opener ?? root, now)
  if (!reason) return false
  if (withdrawn === 0) {
    const lines = await tx
      .select({ ...messageWithSession() })
      .from(messages)
      .where(and(inArray(messages.rootId, roots), sql`${messages.card}->>'event' = 'pr_merge'`, sql`${messages.card}->>'pullRequestId' = ${pr.id}`))
      .orderBy(desc(messages.createdAt), desc(messages.id))
      .limit(20)
    const ids = [...new Set(lines.map((line) => line.sessionId).filter((s): s is string => !!s))]
    const live = new Set(
      ids.length === 0
        ? []
        : (await tx.select({ id: sessions.id, status: sessions.status }).from(sessions).where(inArray(sessions.id, ids)))
            .filter((s) => s.status !== `ended`)
            .map((s) => s.id)
    )
    const due = heldWakeDue({
      needs: true,
      now: now.toISOString(),
      lines: lines.map((line) => ({
        outcome: (line.card as { mergeOutcome?: string | null } | null)?.mergeOutcome ?? null,
        at: new Date(line.createdAt).toISOString(),
        live: !!line.sessionId && live.has(line.sessionId),
      })),
    })
    if (due === `none`) return false
  }
  const candidate = async (row: SessionRow | null) => {
    if (!row) return null
    const seen = await deviceSeen(tx, row.deviceId)
    return { id: row.id, ended: row.status === `ended`, reachable: !row.deviceId || (!!seen && deviceRowIsOnline(seen, now)) }
  }
  const targetId = heldWakeTarget({ opener: await candidate(opener), root: await candidate(root), assistant: await candidate(assistant) })
  const target = [opener, root, assistant].find((row) => row && row.id === targetId)
  if (!target) return false
  await generateTxId(tx)
  await supersedePrMerge(tx, target.id, pr.id)
  await insertMessage(tx, target, {
    authorKind: `user`,
    authorId: target.userId,
    body: heldWakeText(pr.number, reason),
    card: { kind: `event`, event: `pr_merge`, pullRequestId: pr.id, mergeOutcome: `held` },
  })
  return true
}

/** The watchdog's minute: every waiting PR is with a live agent. → wakes. */
export async function reconcileHeldWakes(now: Date = new Date(), opts: { teamIds?: readonly string[] } = {}): Promise<number> {
  // The PRs that may wait + the PRs written in the last minutes (merged,
  // closed, resumed: an old card still waiting withdraws).
  const recent = new Date(now.getTime() - RECENT_MS)
  const candidates = await db
    .select({ id: pullRequests.id })
    .from(pullRequests)
    .where(
      and(
        or(
          and(eq(pullRequests.state, `open`), inArray(pullRequests.mergeState, [`held`, `conflict`, `failing`])),
          gt(pullRequests.updatedAt, recent)
        ),
        opts.teamIds ? inArray(pullRequests.teamId, [...opts.teamIds]) : undefined
      )
    )
  let woken = 0
  for (const { id } of candidates) {
    try {
      if (await db.transaction((tx) => reconcileOne(tx, id, now))) woken++
    } catch (err) {
      console.error(`[held-wake] reconcile ${id} failed`, err)
    }
  }
  return woken
}
