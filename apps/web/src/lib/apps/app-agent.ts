import { and, asc, desc, eq, inArray, isNull, sql } from "drizzle-orm"
import { agents, apps, devices, sessions, teamMembers, type App } from "@/db/schema"
import { agentDefaultsWrite } from "@/lib/agents/runner"
import { db } from "@/db/connection"
import type { Tx } from "@/lib/sessions/tx"

// #EXP-1730 (one-tree model): every app has an AGENT (`apps.agent_id`): the
// app's name, icon and color, owned by its creator. Its root sessions are
// the app's editor chats (#EXP-1849: one per member), its triggers the app's
// automations (#EXP-1848). #EXP-1849: its `device_id` is the app's AGENT
// SLOT: empty (``) = each member's own device, else a device shared with the
// team that runs every member's chat. Created with the app, in the same
// transaction; a standalone (exported) app has none. #FEED-364 (apps.json
// `agentSlot`): a new agent's slot = its owner's DEFAULT device when that
// device is shared with the app's team, else empty.

/** The owner's default device (`is_default`, else the last seen; never a
 *  member space) when it is shared with `teamId`; `` otherwise. */
export async function defaultSlotFor(tx: Tx | typeof db, userId: string, teamId: string): Promise<string> {
  const [device] = await tx
    .select({ deviceId: devices.deviceId, shared: sql<boolean>`${teamId}::uuid = ANY(${devices.sharedTeamIds})` })
    .from(devices)
    .where(and(eq(devices.userId, userId), isNull(devices.spaceHostId)))
    .orderBy(desc(devices.isDefault), desc(devices.lastSeenAt))
    .limit(1)
  return device?.shared ? device.deviceId : ``
}

export async function createAppAgentInTx(tx: Tx, app: App, userId: string): Promise<string> {
  const deviceId = await defaultSlotFor(tx, userId, app.teamId)
  const [agent] = await tx
    .insert(agents)
    .values({
      teamId: app.teamId,
      name: app.name,
      icon: app.icon,
      color: app.color,
      defaults: agentDefaultsWrite(null, { deviceId }),
      ownerId: userId,
      role: `agent`,
    })
    .returning({ id: agents.id })
  await tx.update(apps).set({ agentId: agent!.id }).where(eq(apps.id, app.id))
  // #FEED-409: the agent's OWNER's editor root made before the app had an
  // agent is its conversation from now on (createEditorSessionInTx stamps new
  // ones). Never another member's root, a private one least of all: their
  // sends still reach it (findConversation finds an app agent's root by the app).
  await tx
    .update(sessions)
    .set({ agentId: agent!.id })
    .where(and(eq(sessions.appId, app.id), eq(sessions.userId, userId), isNull(sessions.parentId), isNull(sessions.agentId)))
  return agent!.id
}

/** Who owns the agent an app without one gets: its publisher, else its
 *  creator, while a member of its team, else the team's oldest owner. */
async function agentOwnerFor(tx: Tx, app: App): Promise<string | null> {
  for (const candidate of [app.publishedBy, app.createdBy]) {
    if (!candidate) continue
    const [member] = await tx
      .select({ userId: teamMembers.userId })
      .from(teamMembers)
      .where(and(eq(teamMembers.teamId, app.teamId), eq(teamMembers.userId, candidate)))
      .limit(1)
    if (member) return member.userId
  }
  const [owner] = await tx
    .select({ userId: teamMembers.userId })
    .from(teamMembers)
    .where(and(eq(teamMembers.teamId, app.teamId), eq(teamMembers.role, `owner`)))
    .orderBy(asc(teamMembers.createdAt))
    .limit(1)
  return owner?.userId ?? null
}

/** #FEED-364: the app's agent, created when it has none (an app made before
 *  #EXP-1829). Idempotent under the app's row lock. */
export async function ensureAppAgentInTx(tx: Tx, appId: string): Promise<{ agentId: string; created: boolean } | null> {
  const [app] = await tx.select().from(apps).where(and(eq(apps.id, appId), isNull(apps.deletedAt))).for(`update`).limit(1)
  if (!app) return null
  if (app.agentId) return { agentId: app.agentId, created: false }
  const owner = await agentOwnerFor(tx, app)
  if (!owner) return null
  return { agentId: await createAppAgentInTx(tx, app, owner), created: true }
}

/** #FEED-364: the boot backfill: every live app without an agent gets one.
 *  `teamIds` = only theirs (a real-DB suite's own, #EXP-2922). */
export async function backfillAppAgents(teamIds?: string[]): Promise<number> {
  const rows = await db
    .select({ id: apps.id })
    .from(apps)
    .where(and(isNull(apps.agentId), isNull(apps.deletedAt), teamIds ? inArray(apps.teamId, teamIds) : undefined))
  let created = 0
  for (const { id } of rows) {
    try {
      const result = await db.transaction((tx) => ensureAppAgentInTx(tx, id))
      if (result?.created) created += 1
    } catch (err) {
      console.error(`[app-agents] app ${id} kept no agent:`, err)
    }
  }
  if (created > 0) console.info(`[app-agents] ${created} apps got their agent`)
  return created
}
