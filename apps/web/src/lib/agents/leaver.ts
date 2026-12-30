import { and, asc, desc, eq, inArray, isNotNull, isNull, ne, not, or, sql, type SQL } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, sessions, teamMembers, users } from "@/db/schema"
import { isMemberInTx, isTeamMemberSql } from "@/lib/auth/membership"
import { trainEdge } from "@/lib/merge-train/edge"
import { END_LINES, KILL_REASONS, memberGone } from "@/lib/sessions/end-reasons"
import { endRowsInTx, relayKillSessionsBestEffort } from "@/lib/sessions/lifecycle"
import { postMovedMessage } from "@/lib/sessions/messages"
import type { Tx } from "@/lib/sessions/tx"

// Somebody leaves a team, or is removed from it: what runs there in their
// name ends with their membership (`teamMembers.remove`). Their live sessions
// of that team end with a line saying why; commits, branches and the chats
// stay. A team agent works in its owner's name: its triggers are switched off
// (the Paused rows of Settings > Agents) and the team's owners are told; who
// leaves one switched on owns the agent from then on (`agents.update`). A
// teammate who writes on in an ended chat of theirs becomes its starter
// (`reviveRoot`), unless it ran in the sandbox: that one is over. The watchdog does the same for whoever is gone already or
// started something at that very moment. Other teams and the personal team are never touched.

/** The agent's owner is a member of its team: only then its triggers fire. */
export const agentHasOwner = (): SQL => isTeamMemberSql(agents.ownerId, agents.teamId)

/** The first lock on agents of whatever pauses a team's: in id order and
 *  before any of its rows, so it never deadlocks with the schedules' tick. */
export async function lockTeamAgentsInTx(tx: Tx, teamId: string): Promise<void> {
  await tx.select({ id: agents.id }).from(agents).where(eq(agents.teamId, teamId)).orderBy(asc(agents.id)).for(`no key update`)
}

export interface EndedOfLeaver {
  ids: string[]
  rootIds: string[]
}

/** Ends every live session `userId` started in `teamId`, and the trees of
 *  their conversations with its agents and apps: a group chat they started runs in
 *  their name, so the agent's next message opens a new one. */
export async function endLeaverSessionsInTx(tx: Tx, userId: string, teamId: string, left: boolean): Promise<EndedOfLeaver> {
  const talks = await tx
    .select({ id: sessions.id })
    .from(sessions)
    .where(and(eq(sessions.teamId, teamId), eq(sessions.userId, userId), isNull(sessions.parentId), or(isNotNull(sessions.agentId), isNotNull(sessions.appId))))
  const talkIds = talks.map((row) => row.id)
  if (talkIds.length > 0) {
    // Off the agent: an agent's conversation never ends, and the ended chat
    // outlives the agent.
    await tx.update(agents).set({ groupChatId: null }).where(inArray(agents.groupChatId, talkIds))
    // An app's editor chat leaves its app too: who comes back opens a new one.
    await tx.update(sessions).set({ agentId: null, appId: null }).where(inArray(sessions.rootId, talkIds))
  }
  const rows = await tx
    .select({
      id: sessions.id,
      parentId: sessions.parentId,
      depth: sessions.depth,
      agentId: sessions.agentId,
      rootId: sessions.rootId,
      subagentKey: sessions.subagentKey,
    })
    .from(sessions)
    .where(
      and(
        eq(sessions.teamId, teamId),
        ne(sessions.status, `ended`),
        or(eq(sessions.userId, userId), talkIds.length > 0 ? inArray(sessions.rootId, talkIds) : undefined)
      )
    )
    .orderBy(desc(sessions.depth), asc(sessions.createdAt))
  if (rows.length === 0) return { ids: [], rootIds: [] }
  const line = END_LINES.memberLeft(await nameOf(tx, userId), left)
  const ids: string[] = []
  for (const row of rows) {
    if (row.subagentKey === null) await postMovedMessage(tx, row.id, line)
    ids.push(...(await endRowsInTx(tx, [row], { id: row.id, summary: line }, null, null, null, `stopped`)))
  }
  return { ids, rootIds: [...new Set(rows.map((row) => row.rootId))] }
}

/** After commit: their devices stop them, and what waited on them goes on. */
export async function finishLeaverSessions(ended: EndedOfLeaver): Promise<void> {
  if (ended.ids.length === 0) return
  await relayKillSessionsBestEffort(ended.ids, KILL_REASONS.memberLeft).catch((error: unknown) =>
    console.error(`[leaver] sessions not stopped on their device`, error)
  )
  for (const rootId of ended.rootIds) trainEdge(rootId)
}

export interface PausedAgent {
  id: string
  teamId: string
  name: string
  /** `<owner> left the team` */
  why: string
}

/** Switches off the triggers of the team agents (an app's too) whose owner is
 *  not in their team. Idempotent: only what this call switched off is returned. */
export async function pauseOwnerlessAgentsInTx(tx: Tx, scope?: { ownerIds?: string[]; teamId?: string; left?: boolean }): Promise<PausedAgent[]> {
  const ownerless = await tx
    .select({ id: agents.id })
    .from(agents)
    .where(
      and(
        ne(agents.role, `assistant`),
        sql`jsonb_path_exists(${agents.triggers}, '$[*] ? (!(@.enabled == false))')`,
        not(agentHasOwner()),
        scope?.ownerIds ? inArray(agents.ownerId, scope.ownerIds) : undefined,
        scope?.teamId ? eq(agents.teamId, scope.teamId) : undefined
      )
    )
    .orderBy(asc(agents.id))
    .for(`no key update`)
  if (ownerless.length === 0) return []
  const paused = await tx
    .update(agents)
    .set({
      triggers: sql`(SELECT coalesce(jsonb_agg(t || '{"enabled": false}'::jsonb ORDER BY n), '[]'::jsonb) FROM jsonb_array_elements(${agents.triggers}) WITH ORDINALITY AS e(t, n))`,
      updatedAt: new Date(),
    })
    .where(inArray(agents.id, ownerless.map((agent) => agent.id)))
    .returning({ id: agents.id, teamId: agents.teamId, name: agents.name, ownerId: agents.ownerId, groupChatId: agents.groupChatId })
  const out: PausedAgent[] = []
  for (const agent of paused) {
    const why = memberGone(await nameOf(tx, agent.ownerId), scope?.left ?? false)
    // A chat somebody else started goes on, and says so.
    if (agent.groupChatId) await postMovedMessage(tx, agent.groupChatId, AGENT_PAUSED.line(why))
    out.push({ id: agent.id, teamId: agent.teamId, name: agent.name, why })
  }
  return out
}

/** After commit: the team's owners hear of it, once per agent. */
export async function tellOwnersOfPaused(paused: readonly PausedAgent[]): Promise<void> {
  if (paused.length === 0) return
  const { notifyAgentPaused } = await import(`@/lib/integrations/notifications`)
  for (const agent of paused) {
    const owners = await db
      .select({ id: teamMembers.userId })
      .from(teamMembers)
      .where(and(eq(teamMembers.teamId, agent.teamId), eq(teamMembers.role, `owner`)))
    await notifyAgentPaused({
      teamId: agent.teamId,
      ownerIds: owners.map((row) => row.id),
      title: AGENT_PAUSED.title(agent.name, agent.why),
      body: AGENT_PAUSED.body,
    })
  }
}

/** The watchdog's pass: agents left behind before their owner's leaving paused them. */
export async function pauseOwnerlessAgents(scope?: { ownerIds?: string[] }): Promise<number> {
  const paused = await db.transaction((tx) => pauseOwnerlessAgentsInTx(tx, scope))
  await tellOwnersOfPaused(paused)
  return paused.length
}

/** The watchdog's pass over live sessions whose starter is not in their team:
 *  left before leaving ended them, or started while they were leaving. */
export async function endOrphanedSessions(scope?: { userIds?: string[] }): Promise<number> {
  const gone = await db
    .selectDistinct({ userId: sessions.userId, teamId: sessions.teamId })
    .from(sessions)
    .where(
      and(
        ne(sessions.status, `ended`),
        not(isTeamMemberSql(sessions.userId, sessions.teamId)),
        scope?.userIds ? inArray(sessions.userId, scope.userIds) : undefined
      )
    )
  let count = 0
  for (const { userId, teamId } of gone) {
    const ended = await db.transaction(async (tx) => {
      await lockTeamAgentsInTx(tx, teamId)
      // They may be back since the read above.
      if (await isMemberInTx(tx, userId, teamId)) return { ids: [], rootIds: [] }
      return endLeaverSessionsInTx(tx, userId, teamId, false)
    })
    await finishLeaverSessions(ended)
    count += ended.ids.length
  }
  return count
}

export const AGENT_PAUSED = {
  title: (agent: string, why: string) => `${agent} is paused because ${why}`,
  body: `Switch its triggers on in Settings > Agents to take it over.`,
  line: (why: string) => `Paused because ${why}. An owner can switch its triggers on in Settings > Agents to take it over.`,
} as const

/** The agent's owner is no longer in its team: nothing fires, and who switches
 *  a trigger on again takes it over. */
export async function ownerlessInTx(tx: Tx, agent: { id: string; role: string }): Promise<boolean> {
  if (agent.role === `assistant`) return false
  const [ownerless] = await tx
    .select({ id: agents.id })
    .from(agents)
    .where(and(eq(agents.id, agent.id), not(agentHasOwner())))
    .limit(1)
  return !!ownerless
}

async function nameOf(tx: Tx, userId: string): Promise<string> {
  const [user] = await tx.select({ name: users.name, email: users.email }).from(users).where(eq(users.id, userId)).limit(1)
  return user?.name || user?.email || `Someone`
}
