import { deviceRestrictedUser, SPACE_KEY_MESSAGE } from "@/lib/spaces/context"
import { TRPCError } from "@trpc/server"
import { assistantWithoutDevice } from "@/lib/spaces/no-device"
import { and, desc, eq, gt, inArray, ne, sql } from "drizzle-orm"
import { memberChatsChanged } from "@/lib/agents/assistant-chat"
import type { AgentTrigger, AgentTriggerState } from "@exp/db-schema/domain"
import { contract } from "@exp/domain-contract"
import { db } from "@/db/connection"
import { agents, apps, conversations, messages, sessions, type Agent, type Event, type Session } from "@/db/schema"
import { briefedText } from "@/lib/apps/editor-session"
import { conversationInTx } from "@/lib/agents/conversation"
import { agentRunner } from "@/lib/agents/runner"
import { groupChatAgent } from "@/lib/agents/group-chat"
import { latestCronMatch, parseCron } from "@/lib/agents/cron"
import { askHidden } from "@/lib/sessions/bus"
import { fillPrompt } from "@/lib/agents/app-triggers"
import { causingSessionId, inAutomation } from "@/lib/apps/automation-scope"
import { insertMessage } from "@/lib/sessions/messages"
import type { Tx } from "@/lib/sessions/tx"
import { getSteerRelayConfig, relayPostNudge } from "@/lib/steer"
import { triggerCardHint } from "@exp/domain-contract/agent-settings"
import { agentHasOwner } from "@/lib/agents/leaver"
import { firedEntry, noteTriggerFailure, noteWakeFired } from "@/lib/agents/trigger-failures"

// NEW-2: the SERVER fires an agent's triggers (the device armed nothing
// since migration 0182). A firing = a message into the agent OWNER's
// conversation session (#EXP-1990: a team agent's GROUP CHAT, once
// `AGENT_GROUP_CHATS` is on), authored by the owner (so every device delivers it
// as pending input) and carrying the `trigger_fired` event card. Schedules
// are evaluated every watchdog tick: the window since the last tick (capped
// at `agentTrigger.catchUpHours`) is searched for the latest matching
// minute, so a server that was down over a due time fires ONCE when it is
// back (#FEED-124: caught up, never lost) and a tick never fires twice. A
// schedule never stacks: while its last firing is still unread the tick is
// skipped (S-3: the due schedules of a tick fold into ONE edited tick card;
// a tick with nothing moved in the agent's trees is skipped, unless a due
// schedule carries a prompt: #EXP-2585). Event
// triggers fire as the `events` row lands (`lib/events.ts`),
// never for the agent whose own session emitted it. #EXP-1409: an event
// about a private session (`EventPrivateDetail`) posts its full payload
// only into a conversation whose readers may see that session (the
// #EXP-1399 `askHidden` rule); every other firing quotes the row's own
// ids-only payload. #EXP-1829 (ONE trigger system): an app's agent also
// holds record and webhook triggers (fired by `lib/apps/automations.ts`), and
// a trigger carrying `run` runs one app binding instead of posting a card;
// a `prompt` leads the card's text.

const HOUR = 60 * 60 * 1000
const MIN = 60 * 1000

export const TRIGGER_COPY = {
  schedule: (cron: string, tz: string | null, caughtUp: boolean) =>
    `Schedule \`${cron}\`${tz ? ` (${tz})` : ``} fired${caughtUp ? ` (caught up: this tick was missed earlier)` : ``}.`,
  event: (event: Pick<Event, `name` | `payload` | `emittedBy`>) =>
    `Event \`${event.name}\` (from ${event.emittedBy === `session` ? `a session` : event.emittedBy === `user` ? `a person` : `the server`}):\n\n\`\`\`json\n${JSON.stringify(event.payload, null, 2)}\n\`\`\``,
} as const

export function enabledTriggers(agent: Pick<Agent, `triggers`>): AgentTrigger[] {
  return (agent.triggers ?? []).filter(
    (trigger) => trigger && typeof trigger === `object` && trigger.enabled !== false && typeof trigger.id === `string`
  )
}

/** The full payload of an event about a private session (`origin`), for
 *  the firings whose readers may see it (`EmitEventArgs.privateDetail`). */
export interface EventPrivateDetail {
  origin: Pick<Session, `shared` | `userId`>
  payload: Record<string, unknown>
}

/** Posts a firing into the owner's conversation (pending input).
 *  #EXP-2583: and says so on the team stream (`trigger.fired`). */
async function postFiring(
  tx: Tx,
  agent: Agent,
  trigger: AgentTrigger,
  body: string | ((conversation: Session) => string),
  event: Event | null
): Promise<{ ownerId: string; deviceId: string } | null> {
  let sessionId: string | null = null
  const host = await postAgentInputInTx(
    tx,
    agent,
    agent.ownerId,
    (conversation) => {
      sessionId = conversation.id
      return typeof body === `function` ? body(conversation) : body
    },
    { triggerId: trigger.id, eventId: event?.id ?? null, name: event?.name ?? null }
  )
  await emitTriggerFiredInTx(tx, agent, trigger, sessionId, event)
  return host
}

/** #EXP-2583 (contract events.observabilityNames): the stream's names. */
export const TRIGGER_EVENT = { fired: `trigger.fired`, failed: `trigger.failed` } as const
const isTriggerEvent = (name: string) => name === TRIGGER_EVENT.fired || name === TRIGGER_EVENT.failed

/** `trigger.fired` for a firing the server posted; never for one a
 *  `trigger.*` event caused (no loops). */
async function emitTriggerFiredInTx(
  tx: Tx,
  agent: Pick<Agent, `id` | `teamId`>,
  trigger: Pick<AgentTrigger, `id` | `kind`>,
  sessionId: string | null,
  event: Pick<Event, `name`> | null
): Promise<void> {
  if (event && isTriggerEvent(event.name)) return
  const { emitEventInTx } = await import(`@/lib/events`)
  await emitEventInTx(tx, {
    teamId: agent.teamId,
    name: TRIGGER_EVENT.fired,
    payload: { agentId: agent.id, triggerId: trigger.id, kind: trigger.kind, sessionId, name: event?.name ?? null },
    emittedBy: { server: true },
  })
}

export interface TriggerFailure {
  agentId: string
  teamId: string
  triggerId: string
  kind: string
  reason: string
}

/** `trigger.failed` for due firings that could not be posted, each in its
 *  own transaction after the failed one (best-effort). */
export async function emitTriggerFailures(failures: readonly TriggerFailure[]): Promise<void> {
  if (failures.length === 0) return
  const { emitEventInTx } = await import(`@/lib/events`)
  for (const f of failures) {
    // #FEED-365: identical failures in a row pause the trigger.
    await noteTriggerFailure(f.agentId, f.triggerId, f.reason)
    await db
      .transaction((tx) =>
        emitEventInTx(tx, {
          teamId: f.teamId,
          name: TRIGGER_EVENT.failed,
          payload: { agentId: f.agentId, triggerId: f.triggerId, kind: f.kind, reason: f.reason.slice(0, 500) },
          emittedBy: { server: true },
        })
      )
      .catch((err) => console.warn(`[agent-triggers] trigger.failed not emitted:`, err))
  }
}

const failureReason = (error: unknown) => (error instanceof Error ? error.message : String(error))

/** A `trigger_fired` card + its line as pending input in `userId`'s
 *  conversation with the agent (created when missing), authored by that
 *  member so every device delivers it. Returns the host to nudge
 *  (`nudgeAgentHost`). #EXP-1383: an assignment's nudge rides it too
 *  (no trigger, the issue as its entity). */
export async function postAgentInputInTx(
  tx: Tx,
  agent: Agent,
  userId: string,
  body: string | ((conversation: Session) => string),
  card: { triggerId: string | null; eventId: string | null; name: string | null; issueId?: string | null }
): Promise<{ ownerId: string; deviceId: string } | null> {
  // #EXP-2161: a space's write wakes no agent in its member's name.
  if (deviceRestrictedUser() === userId) throw new TRPCError({ code: `FORBIDDEN`, message: SPACE_KEY_MESSAGE })
  const { session, created } = await conversationInTx(tx, agent, userId)
  await noteAgentRun(tx, agent.id)
  const text = typeof body === `function` ? body(session) : body
  // #EXP-1849: a fresh app root opens with the app brief, like the editor's.
  const brief = created && session.appId ? await appBriefOf(tx, session.appId) : null
  await insertMessage(tx, session, {
    authorKind: `user`,
    authorId: userId,
    body: brief ? `${brief}\n\n${text}` : text,
    card: {
      kind: `event`,
      event: `trigger_fired`,
      agentId: agent.id,
      triggerId: card.triggerId,
      eventId: card.eventId,
      name: card.name,
      ...(card.issueId ? { issueId: card.issueId } : {}),
    },
  })
  // #EXP-1849: the row's own device (an app agent's slot may be empty).
  return created ?? { ownerId: agent.ownerId, deviceId: session.deviceId ?? agentRunner(agent).deviceId }
}

/** #EXP-2583: a wake the server posts into an agent counts as its run
 *  (`agents.last_run_at`, `run_count`; server-only). */
export async function noteAgentRun(tx: Tx, agentId: string, at: Date = new Date()): Promise<void> {
  await tx
    .update(agents)
    .set({ lastRunAt: at, runCount: sql`${agents.runCount} + 1` })
    .where(eq(agents.id, agentId))
}

/** The app brief of a fresh app root (`editorBrief`). */
async function appBriefOf(tx: Tx, appId: string): Promise<string | null> {
  const [app] = await tx.select().from(apps).where(eq(apps.id, appId)).limit(1)
  return app ? briefedText(app, undefined) : null
}

function nudge(host: { ownerId: string; deviceId: string } | null) {
  const config = getSteerRelayConfig()
  if (!config || !host) return
  void relayPostNudge(config, host.ownerId, host.deviceId)
}

/** Wakes the device that runs a firing (best-effort relay poke). */
export function nudgeAgentHost(host: { ownerId: string; deviceId: string } | null) {
  nudge(host)
}

/** S-3: the owner's schedule TICK card the next firing folds into: the
 *  unread one, else the newest one when no person message came after it
 *  (then it is re-armed: unread again). Null = post a new card. */
async function foldableTick(tx: Tx, agent: Agent): Promise<{ id: string; pending: boolean; sessionId: string } | null> {
  const [row] = await tx
    .select({ id: messages.id, consumedAt: messages.consumedAt, conversationId: messages.conversationId, createdAt: messages.createdAt, sessionId: sessions.id })
    .from(messages)
    .innerJoin(conversations, eq(conversations.id, messages.conversationId))
    .innerJoin(sessions, eq(sessions.id, conversations.sessionId))
    .where(
      and(
        eq(sessions.agentId, agent.id),
        // #EXP-1990: a team agent's firings land in its group chat.
        groupChatAgent(agent) && agent.groupChatId
          ? eq(sessions.id, agent.groupChatId)
          : eq(sessions.userId, agent.ownerId),
        sql`${messages.card}->>'event' = 'trigger_fired' AND ${messages.card}->>'eventId' IS NULL AND ${messages.card}->>'triggerId' IS NOT NULL`
      )
    )
    .orderBy(desc(messages.createdAt))
    .limit(1)
  if (!row) return null
  if (row.consumedAt === null) return { id: row.id, pending: true, sessionId: row.sessionId }
  const [later] = await tx
    .select({ id: messages.id })
    .from(messages)
    .where(
      and(
        eq(messages.conversationId, row.conversationId),
        eq(messages.authorKind, `user`),
        ne(messages.id, row.id),
        gt(messages.createdAt, row.createdAt)
      )
    )
    .limit(1)
  return later ? null : { id: row.id, pending: false, sessionId: row.sessionId }
}

/** S-3: whether anything moved in the agent's watched trees (the chats
 *  it started, the sub-sessions of its conversations) since `since`. An
 *  agent with no tree at all always counts as changed (nothing to judge
 *  by: its schedule is its own work). */
async function treesChanged(tx: Tx, agent: Agent, since: Date): Promise<boolean> {
  const trees = sql`(
    ${sessions.rootId} IN (SELECT id FROM sessions r WHERE r.started_by_agent_id = ${agent.id})
    OR (${sessions.rootId} IN (SELECT id FROM sessions c WHERE c.agent_id = ${agent.id}) AND ${sessions.id} <> ${sessions.rootId})
  )`
  const [any] = await tx
    .select({ id: sessions.id })
    .from(sessions)
    .where(and(eq(sessions.teamId, agent.teamId), trees))
    .limit(1)
  if (!any) return true
  const [moved] = await tx
    .select({ id: sessions.id })
    .from(sessions)
    .where(and(eq(sessions.teamId, agent.teamId), trees, gt(sessions.lastActivityAt, since)))
    .limit(1)
  return !!moved
}

/** One tick of every agent's schedules. Returns the firings posted. S-3:
 *  every schedule due this tick folds into ONE tick card per agent
 *  conversation, edited in place while it is unread (or the newest thing no
 *  person message answered: then it is re-armed), and a tick is skipped
 *  when nothing moved in the agent's watched trees since its last firing.
 *  Never stacks: an unread tick only takes the newer text. `ownerIds` = only
 *  their agents: a real-DB suite ticks its own, never a parallel suite's
 *  (#EXP-2925). */
export async function fireScheduledTriggers(now: Date = new Date(), ownerIds?: string[]): Promise<number> {
  const catchUpSince = new Date(now.getTime() - contract.agentTrigger.catchUpHours * HOUR)
  const hosts: Array<{ ownerId: string; deviceId: string } | null> = []
  const runs: Array<{ agentId: string; triggerId: string; at: Date }> = []
  const failures: TriggerFailure[] = []
  const fired = await db.transaction(async (tx) => {
    const rows = await tx
      .select()
      .from(agents)
      .where(and(sql`${agents.triggers} @> '[{"kind": "schedule", "enabled": true}]'::jsonb`, agentHasOwner(), ownerIds ? inArray(agents.ownerId, ownerIds) : undefined))
      // No key changes: a conversation's foreign key check passes meanwhile.
      .for(`no key update`, { skipLocked: true })
    let count = 0
    for (const agent of rows) {
      const state: AgentTriggerState = { ...(agent.triggerState ?? {}) }
      let changed = false
      const due: Array<{ trigger: AgentTrigger; cron: string; tz: string | null; at: Date; caughtUp: boolean }> = []
      let lastFired: Date | null = null
      for (const trigger of enabledTriggers(agent)) {
        if (trigger.kind !== `schedule`) continue
        const fields = parseCron(trigger.cron)
        if (!fields) continue
        const entry = { ...(state[trigger.id] ?? {}) }
        const firedAt = entry.firedAt ? new Date(entry.firedAt) : null
        if (!trigger.run && firedAt && !Number.isNaN(firedAt.getTime()) && (!lastFired || firedAt > lastFired)) lastFired = firedAt
        const checkedAt = entry.checkedAt ? new Date(entry.checkedAt) : null
        entry.checkedAt = now.toISOString()
        state[trigger.id] = entry
        changed = true
        // A trigger seen for the first time is ARMED: it fires from the
        // next due minute on, never retroactively.
        if (!checkedAt || Number.isNaN(checkedAt.getTime())) continue
        const after = checkedAt > catchUpSince ? checkedAt : catchUpSince
        const at = latestCronMatch(fields, after, now, trigger.tz ?? null)
        if (!at) continue
        // #EXP-2161: an Assistant without a device: the tick is spent.
        if (assistantWithoutDevice(agent)) {
          failures.push({ agentId: agent.id, teamId: agent.teamId, triggerId: trigger.id, kind: `schedule`, reason: `The Assistant has no device` })
          continue
        }
        // #EXP-1829: a `run` trigger runs its app binding (no card, no fold,
        // never skipped as quiet), after the tick's transaction.
        if (trigger.run) {
          runs.push({ agentId: agent.id, triggerId: trigger.id, at })
          entry.firedAt = at.toISOString()
          continue
        }
        due.push({ trigger, cron: trigger.cron, tz: trigger.tz ?? null, at, caughtUp: now.getTime() - at.getTime() > 2 * MIN })
      }
      // #EXP-1439: an Assistant watches ALL its member's chats in the team.
      const moved = (since: Date) =>
        agent.role === `assistant` ? memberChatsChanged(tx, agent, since) : treesChanged(tx, agent, since)
      // #EXP-2585: a prompted schedule is its own work (a daily triage of an
      // outside system): never skipped as quiet, or it stops for good once
      // the agent's old trees went still.
      const prompted = due.some((d) => !!d.trigger.prompt?.trim())
      if (due.length > 0 && (prompted || !lastFired || (await moved(lastFired)))) {
        const body = due
          .map((d) => {
            // #FEED-365: the woken agent's way to say the run failed.
            const line = `${TRIGGER_COPY.schedule(d.cron, d.tz, d.caughtUp)} ${triggerCardHint(d.trigger.id)}`
            return d.trigger.prompt ? `${fillPrompt(d.trigger.prompt, { firedAt: d.at.toISOString() })}\n\n${line}` : line
          })
          .join(`\n`)
        try {
          const tick = await foldableTick(tx, agent)
          if (tick) {
            await tx
              .update(messages)
              .set({ body, updatedAt: now, ...(tick.pending ? {} : { consumedAt: null }) })
              .where(eq(messages.id, tick.id))
            if (!tick.pending) {
              hosts.push({ ownerId: agent.ownerId, deviceId: agentRunner(agent).deviceId })
              // #EXP-2583: a re-armed tick is a run (an unread one is the same run).
              await noteAgentRun(tx, agent.id, now)
              // #EXP-2583: a re-armed card is a firing (an unread one taking
              // new text is the same firing).
              await emitTriggerFiredInTx(tx, agent, due[0]!.trigger, tick.sessionId, null)
            }
          } else {
            hosts.push(await postFiring(tx, agent, due[0]!.trigger, body, null))
          }
          // #FEED-365: a firing after one that reported nothing resets its count.
          for (const d of due) state[d.trigger.id] = firedEntry(state[d.trigger.id] ?? {}, d.at.toISOString())
          count += due.length
        } catch (error) {
          // The agent's device is gone for its owner: nothing can run the
          // firing; the tick moves on (the owner fixes the device).
          console.warn(`[agent-triggers] schedules of agent ${agent.id} not fired:`, error)
          for (const d of due) {
            failures.push({ agentId: agent.id, teamId: agent.teamId, triggerId: d.trigger.id, kind: `schedule`, reason: failureReason(error) })
          }
        }
      }
      // Entries of triggers that no longer exist are dropped.
      const live = new Set(enabledTriggers(agent).map((trigger) => trigger.id))
      for (const key of Object.keys(state)) {
        if (!live.has(key)) {
          delete state[key]
          changed = true
        }
      }
      if (changed) {
        await tx.update(agents).set({ triggerState: state }).where(eq(agents.id, agent.id))
      }
    }
    return count
  })
  for (const host of hosts) nudge(host)
  await emitTriggerFailures(failures)
  if (runs.length > 0) {
    // Loaded lazily: the executor pulls in the broker and the MCP server.
    const { runScheduledTrigger } = await import(`@/lib/apps/automations`)
    for (const run of runs) {
      await runScheduledTrigger(run.agentId, run.triggerId, run.at).catch(async (err) => {
        console.error(`[agent-triggers] scheduled run failed:`, err)
        const [row] = await db.select({ teamId: agents.teamId }).from(agents).where(eq(agents.id, run.agentId)).limit(1)
        if (row) await emitTriggerFailures([{ agentId: run.agentId, teamId: row.teamId, triggerId: run.triggerId, kind: `schedule`, reason: failureReason(err) }])
      })
    }
  }
  return fired + runs.length
}

/** An `events` row landed: every enabled event trigger on its name in the
 *  team fires, except the agent whose own session emitted it. */
export async function fireEventTriggersInTx(
  tx: Tx,
  event: Event,
  privateDetail?: EventPrivateDetail
): Promise<number> {
  const rows = await tx
    .select()
    .from(agents)
    .where(
      and(
        eq(agents.teamId, event.teamId),
        agentHasOwner(),
        sql`${agents.triggers} @> ${JSON.stringify([{ kind: `event`, enabled: true, name: event.name }])}::jsonb`
      )
    )
  if (rows.length === 0) return 0
  const emitterAgentId = event.sessionId
    ? ((
        await tx
          .select({ agentId: sql<string | null>`coalesce(${sessions.agentId}, ${sessions.startedByAgentId})` })
          .from(sessions)
          .where(sql`${sessions.id} = (SELECT root_id FROM sessions WHERE id = ${event.sessionId})`)
          .limit(1)
      )[0]?.agentId ?? null)
    : null
  const body = (conversation: Session) =>
    TRIGGER_COPY.event(
      privateDetail && !askHidden(conversation, privateDetail.origin)
        ? { ...event, payload: privateDetail.payload }
        : event
    )
  let count = 0
  const hosts: Array<{ ownerId: string; deviceId: string } | null> = []
  const runAgents: string[] = []
  // #EXP-2583: a `trigger.*` event never fires the agent it is about.
  const aboutAgent = isTriggerEvent(event.name) ? ((event.payload as { agentId?: unknown } | null)?.agentId ?? null) : null
  const failures: TriggerFailure[] = []
  const fired: Array<{ agentId: string; triggerId: string }> = []
  for (const agent of rows) {
    if (agent.id === aboutAgent) continue
    if (assistantWithoutDevice(agent)) continue
    const listening = enabledTriggers(agent).filter((trigger) => trigger.kind === `event` && trigger.name === event.name)
    // #EXP-1829: an app agent's `run` event triggers run after the commit.
    if (listening.some((trigger) => trigger.run)) runAgents.push(agent.id)
    if (agent.id === emitterAgentId) continue
    for (const trigger of listening) {
      if (trigger.run) continue
      try {
        hosts.push(
          await postFiring(
            tx,
            agent,
            trigger,
            (conversation) => {
              const line = `${body(conversation)}\n\n${triggerCardHint(trigger.id)}`
              return trigger.prompt ? `${fillPrompt(trigger.prompt, { event: { ...(event.payload ?? {}), name: event.name }, firedAt: event.createdAt.toISOString() })}\n\n${line}` : line
            },
            event
          )
        )
        count += 1
        fired.push({ agentId: agent.id, triggerId: trigger.id })
      } catch (error) {
        console.warn(`[agent-triggers] event trigger ${trigger.id} of agent ${agent.id} not fired:`, error)
        if (!isTriggerEvent(event.name)) {
          failures.push({ agentId: agent.id, teamId: agent.teamId, triggerId: trigger.id, kind: `event`, reason: failureReason(error) })
        }
      }
    }
  }
  for (const host of hosts) nudge(host)
  // After the emitting transaction: a failed post may have aborted it.
  if (failures.length > 0) setImmediate(() => void emitTriggerFailures(failures))
  // #FEED-365: after the commit too (the post may hold the agent's row).
  if (fired.length > 0) {
    setImmediate(() => {
      for (const f of fired) void noteWakeFired(f.agentId, f.triggerId).catch((err) => console.warn(`[agent-triggers] firing not noted:`, err))
    })
  }
  // The loop guard: what an automation run emits runs nothing.
  if (runAgents.length > 0 && !inAutomation()) {
    const causing = causingSessionId()
    void import(`@/lib/apps/automations`)
      .then((m) => m.fireEventAutomations(event, runAgents, causing))
      .catch((err) => console.error(`[automations] event trigger failed:`, err))
  }
  return count
}
