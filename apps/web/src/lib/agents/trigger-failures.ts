import { eq, sql } from "drizzle-orm"
import type { AgentTrigger, AgentTriggerState } from "@exp/db-schema/domain"
import { failureReset, nextTriggerFailure, triggerPausedNotice, triggerSummary } from "@exp/domain-contract/agent-settings"
import { db } from "@/db/connection"
import { agents, sessions } from "@/db/schema"

// #FEED-365 (agent-settings.json `triggerFailures`): a trigger that fails the
// same way `pauseAfter` times in a row switches itself off (`enabled: false`,
// the Paused row ×4) and tells its agent's owner once. A failure = a firing
// the server could not post, a `run` that ended error/denied, or the woken
// agent's own `trigger.failed` emit. A firing that went fine resets it.

type Entry = NonNullable<AgentTriggerState[string]>

const FAIL_KEYS = [`failReason`, `failCount`, `failedAt`] as const

/** The entry without its failure bookkeeping. */
export function withoutFailures(entry: Entry): Entry {
  const next: Record<string, unknown> = { ...entry }
  for (const key of FAIL_KEYS) delete next[key]
  return next as Entry
}

/** A wake firing's new entry: `firedAt` moves on, and when the previous
 *  firing reported nothing since (`failureReset`) the count goes. */
export function firedEntry(entry: Entry, firedAt: string): Entry {
  return { ...(failureReset(entry) ? withoutFailures(entry) : entry), firedAt }
}

/** SQL patching one trigger's entry: `|| patch`, minus `drop` keys. */
function patchSql(triggerId: string, patch: Record<string, unknown>, drop: readonly string[] = []) {
  let entry = sql`coalesce(${agents.triggerState} -> ${triggerId}::text, '{}'::jsonb)`
  for (const key of drop) entry = sql`(${entry} - ${key}::text)`
  return sql`${agents.triggerState} || jsonb_build_object(${triggerId}::text, ${entry} || ${JSON.stringify(patch)}::jsonb)`
}

/** A wake fired outside the schedule tick (an event, a record or webhook
 *  wake): its entry's `firedAt`, resetting a count the last wake left. */
export async function noteWakeFired(agentId: string, triggerId: string, at: Date = new Date()): Promise<void> {
  await db.transaction(async (tx) => {
    const [agent] = await tx.select({ triggerState: agents.triggerState }).from(agents).where(eq(agents.id, agentId)).for(`update`)
    if (!agent) return
    const entry = firedEntry(agent.triggerState?.[triggerId] ?? {}, at.toISOString())
    await tx
      .update(agents)
      .set({ triggerState: sql`${agents.triggerState} || jsonb_build_object(${triggerId}::text, ${JSON.stringify(entry)}::jsonb)` })
      .where(eq(agents.id, agentId))
  })
}

/** A run that ended ok: its count goes. */
export async function noteTriggerSuccess(agentId: string, triggerId: string): Promise<void> {
  await db.update(agents).set({ triggerState: patchSql(triggerId, {}, FAIL_KEYS) }).where(eq(agents.id, agentId))
}

/** One failure of a trigger; pauses it at `pauseAfter` identical ones in a
 *  row and tells the owner. Returns whether it paused. Best-effort. */
export async function noteTriggerFailure(agentId: string, triggerId: string, reason: string, now: Date = new Date()): Promise<boolean> {
  try {
    const paused = await db.transaction(async (tx) => {
      const [agent] = await tx.select().from(agents).where(eq(agents.id, agentId)).for(`no key update`)
      if (!agent) return null
      const trigger = (agent.triggers ?? []).find((t) => t?.id === triggerId)
      // A trigger switched off (or gone) counts nothing more.
      if (!trigger || trigger.enabled === false) return null
      const next = nextTriggerFailure(agent.triggerState?.[triggerId] ?? {}, reason)
      const triggers: AgentTrigger[] | undefined = next.pause
        ? (agent.triggers ?? []).map((t) => (t?.id === triggerId ? { ...t, enabled: false } : t))
        : undefined
      await tx
        .update(agents)
        .set({
          triggerState: patchSql(triggerId, { failReason: next.failReason, failCount: next.failCount, failedAt: now.toISOString() }),
          ...(triggers ? { triggers, updatedAt: now } : {}),
        })
        .where(eq(agents.id, agentId))
      return next.pause ? { agent, trigger, n: next.failCount, reason: next.failReason } : null
    })
    if (!paused) return false
    const { notifyTriggerPaused } = await import(`@/lib/integrations/notifications`)
    const notice = triggerPausedNotice(paused.agent.name, triggerSummary({ ...paused.trigger, enabled: true }), paused.n, paused.reason)
    await notifyTriggerPaused({ teamId: paused.agent.teamId, ownerId: paused.agent.ownerId, ...notice })
    return true
  } catch (err) {
    console.warn(`[agent-triggers] failure of trigger ${triggerId} not counted:`, err)
    return false
  }
}

/** The agent's own session said its woken run failed (`events_emit
 *  trigger.failed {triggerId, reason}`): counted only from a session of
 *  that agent's tree, for one of its triggers. */
export async function noteReportedFailure(sessionId: string, payload: Record<string, unknown>): Promise<boolean> {
  const triggerId = typeof payload.triggerId === `string` ? payload.triggerId : null
  if (!triggerId) return false
  const [root] = await db
    .select({ agentId: sql<string | null>`coalesce(${sessions.agentId}, ${sessions.startedByAgentId})` })
    .from(sessions)
    .where(sql`${sessions.id} = (SELECT root_id FROM sessions WHERE id = ${sessionId})`)
    .limit(1)
  if (!root?.agentId) return false
  const reason = typeof payload.reason === `string` ? payload.reason : ``
  return noteTriggerFailure(root.agentId, triggerId, reason)
}

/** `agents.update`: a trigger switched back on starts with a clean count. */
export function reenabledTriggerIds(before: readonly AgentTrigger[], after: readonly AgentTrigger[]): string[] {
  const off = new Set(before.filter((t) => t?.enabled === false).map((t) => t.id))
  return after.filter((t) => t?.enabled !== false && off.has(t.id)).map((t) => t.id)
}

/** The SQL that clears those triggers' counts in `trigger_state`. */
export function clearFailuresSql(triggerIds: readonly string[]) {
  let state = sql`${agents.triggerState}`
  for (const id of triggerIds) {
    let entry = sql`coalesce(${agents.triggerState} -> ${id}::text, '{}'::jsonb)`
    for (const key of FAIL_KEYS) entry = sql`(${entry} - ${key}::text)`
    state = sql`(${state} || jsonb_build_object(${id}::text, ${entry}))`
  }
  return state
}
