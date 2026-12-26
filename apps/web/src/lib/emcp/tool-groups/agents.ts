// #EXP-2407: Agents and events. Moved verbatim out of tools.ts's
// registerExponentialTools, which composes the groups in registration order.
import { contract } from "@exp/domain-contract"
import { AGENT_MCP_ROW, ASSISTANT_COPY } from "@exp/domain-contract/agent-settings"
import { TRPCError } from "@trpc/server"
import { z } from "zod"
import { AGENT_INSTRUCTIONS_MAX_BYTES, agentFacetsSchema, agentTriggerKindValues, agentTriggersSchema, boardIconSchema, eventNameSchema, eventPayloadSchema, hexColorSchema, SKILLS_PER_SESSION_MAX } from "@exp/db-schema/domain"
import { PROTECTION_EVENTS } from "@/lib/ecode/protected-branch"
import { and, desc, eq, isNull } from "drizzle-orm"
import { db } from "@/db/connection"
import { apps, events } from "@/db/schema"
import { assertTeamMember } from "@/lib/team-membership"
import { findConversation, loadAgentForUser } from "@/lib/agents/conversation"
import { emitEventInTx } from "@/lib/events"
import { TRIGGER_EVENT } from "@/lib/agents/triggers"
import { noteReportedFailure } from "@/lib/agents/trigger-failures"
import { err, ok } from "../helpers"
import { viaAppOf } from "../via-app"
import { emitName } from "@exp/eengine/express-events"
import { assertTeamFullyGranted, assertTeamVisible } from "../scope"
import { caller, page, pageInput, READ_ONLY, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"

// #EXP-2583 (agent-settings.json `assistant`): what an agent may change on
// the built-in Assistant over MCP, said where it is read and where an edit
// is refused, so a session never guesses.
export const ASSISTANT_EDITABLE = [`name`, `deviceId`, `cli`, `account`, `model`, `skillIds`, `mcpServerIds`, `triggers`] as const
const ASSISTANT_EDIT_NOTE = `The Assistant's prompt is built in: its instructions can't change. Editable: ${ASSISTANT_EDITABLE.join(`, `)} (one check-in schedule, no events), by its own member only. Rules for every session of a team are the team instructions: exponential_teams_write {op: "update", id, instructions} (team owners).`
const ASSISTANT_SCOPE_NOTE = `Your Assistant lives in your personal team, outside this session's teams: read or edit it from your own Assistant conversation (or Settings › Assistant). ${ASSISTANT_EDIT_NOTE}`

/** An Assistant read or written from a session confined to other teams. */
async function assertAgentGranted(access: ToolScope[`access`], agent: { role: string; teamId: string }) {
  if (access.full) return
  try {
    assertTeamFullyGranted(access, agent.teamId)
  } catch (e) {
    throw agent.role === `assistant` ? new Error(ASSISTANT_SCOPE_NOTE) : e
  }
}

export function registerAgentTools(scope: ToolScope) {
  const { server, user, request, access, loadCallerSession, ownerOnly } = scope

  // -----------------------------------------------------------------------
  // Agents (NEW-2: definitions; message one with exponential_sessions_send
  // {agentId}) and events (the team's event stream; agent triggers listen)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_agents_list`,
    {
      annotations: READ_ONLY,
      description: `List a team's agents: id, name, triggers (schedules and the event names they listen on), device and owner. lead: true = the team's lead Assistant, whom every member's Assistant reports to. Message one with exponential_sessions_send {agentId, text}.`,
      inputSchema: strictInput({ teamId: uuidString, ...pageInput }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        if (!access.full) assertTeamFullyGranted(access, teamId)
        const result = await caller(user, request).agents.list({ teamId })
        return ok(page(result.agents, limit, offset))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_agents_get`,
    {
      annotations: READ_ONLY,
      description: `Read one agent by UUID: name, triggers, device, owner and its instructions.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        const agent = await loadAgentForUser(user.id, id)
        await assertAgentGranted(access, agent)
        const { triggerState: _state, ...rest } = agent
        // #EXP-1730: its root session (phase A: your conversation with it)
        // and the app it builds, if any.
        const [[root], [app]] = await Promise.all([
          // #EXP-1990: a team agent's group chat, else your conversation with it.
          findConversation(db, agent, user.id).then((row) => (row ? [{ id: row.id }] : [])),
          db.select({ slug: apps.slug }).from(apps).where(and(eq(apps.agentId, id), isNull(apps.deletedAt))).limit(1),
        ])
        // #EXP-2583: an Assistant's stored instructions are never read (its
        // prompt is built in); say what is editable instead.
        const assistant = agent.role === `assistant` ? { instructions: null, editable: [...ASSISTANT_EDITABLE], note: ASSISTANT_EDIT_NOTE } : {}
        return ok({ ...rest, ...assistant, rootSessionId: root?.id ?? null, appSlug: app?.slug ?? null })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #FEED-195 (agent-settings.json MCP): the settings page's writes, owners
  // only, through the same router.
  const agentFields = {
    instructions: z.string().max(AGENT_INSTRUCTIONS_MAX_BYTES).optional(),
    skillIds: z.array(uuidString).max(SKILLS_PER_SESSION_MAX).optional(),
    mcpServerIds: z.array(uuidString).max(AGENT_MCP_ROW.max).optional(),
    triggers: agentTriggersSchema.optional(),
    icon: boardIconSchema.nullable().optional(),
    color: hexColorSchema.nullable().optional(),
    cli: z.string().min(1).max(16).optional(),
    account: z.string().min(1).max(64).nullable().optional(),
    model: z.string().min(1).max(64).nullable().optional(),
    // #FEED-365 (agent-settings.json `repository`).
    repositoryId: uuidString.nullable().optional(),
  }

  server.registerTool(
    `exponential_agents_create`,
    {
      description: `Create a team agent (owners only). deviceId = a device you may start on (exponential_devices list). instructions = its markdown prompt. skillIds / mcpServerIds = skills / team MCP servers every run starts with. triggers = [{kind: "schedule", cron: 5-field, tz?: IANA} | {kind: "event", name}] (+ prompt?: the wake's text), enabled: false switches one off; none = it only waits for messages. An app's agent also takes record/webhook kinds and run (apps catalog, section automations). cli, account, model = what it runs on (default: the device's). repositoryId = a team repository its conversations start in (a worktree; null = a scratch dir). Returns the agent.`,
      inputSchema: strictInput({
        teamId: uuidString,
        name: agentFacetsSchema.shape.name,
        deviceId: agentFacetsSchema.shape.deviceId,
        ...agentFields,
      }),
    },
    async ({ triggers, instructions, ...input }) => {
      try {
        assertTeamFullyGranted(access, input.teamId)
        const result = await caller(user, request).agents.create({
          ...input,
          instructions: instructions ?? ``,
          triggers: triggers ?? [],
        })
        const { triggerState: _state, ...rest } = result.agent
        return ok(rest)
      } catch (e) {
        return err(ownerOnly(e, `agents`))
      }
    }
  )

  server.registerTool(
    `exponential_agents_update`,
    {
      description: `Update an agent by UUID (owners only; your own Assistant is yours: its prompt is built in, get lists what is editable). Pass only what changes. triggers REPLACES the whole list: keep each kept trigger's id from get, or its firing history resets (a kept one keeps prompt/run unless named); enabled: false switches one off. An app's automations are its agent's triggers (apps catalog, section automations). A new deviceId moves its conversations there; a new repositoryId (null = none) ends them, the next starts in it. A trigger failing the same way 3 times in a row switches itself off. New instructions apply from its next conversation: exponential_sessions_send {agentId, text: "/new"} starts it. Returns the agent.`,
      inputSchema: strictInput({
        id: uuidString,
        name: agentFacetsSchema.shape.name.optional(),
        deviceId: agentFacetsSchema.shape.deviceId.optional(),
        ...agentFields,
      }),
    },
    async (input) => {
      try {
        if (!access.full) await assertAgentGranted(access, await loadAgentForUser(user.id, input.id))
        // #EXP-1829: an MCP writer sees every kind (agents get), so its list is whole.
        const result = await caller(user, request).agents.update({ ...input, ...(input.triggers ? { triggerKinds: [...agentTriggerKindValues] } : {}) })
        return ok(result.agent)
      } catch (e) {
        // #EXP-2583: the settings page's short refusal, spelled out for an agent.
        if (e instanceof TRPCError && e.message === ASSISTANT_COPY.promptFixed) return err(new Error(ASSISTANT_EDIT_NOTE))
        return err(ownerOnly(e, `agents`))
      }
    }
  )

  server.registerTool(
    `exponential_agents_delete`,
    {
      description: `Delete a team agent by UUID (owners only) and every conversation with it, trees included. Cannot be undone; an Assistant is refused.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        if (!access.full) assertTeamFullyGranted(access, (await loadAgentForUser(user.id, id)).teamId)
        await caller(user, request).agents.delete({ id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(ownerOnly(e, `agents`))
      }
    }
  )

  server.registerTool(
    `exponential_events_emit`,
    {
      description: `Emit a team event: name (free text, e.g. ui-changed; builtins are ${contract.events.builtinNames.join(`, `)}) plus a JSON payload. Every agent with an event trigger on that name is woken with it; never your own agent. teamId defaults to your session's.`,
      inputSchema: strictInput({
        teamId: uuidString.optional(),
        name: z.string().min(1).max(128),
        payload: z.record(z.string(), z.unknown()).optional(),
      }),
    },
    async ({ teamId: namedTeam, name, payload }) => {
      try {
        const own = await loadCallerSession()
        const teamId = namedTeam ?? own?.teamId
        if (!teamId) throw new Error(`Pass teamId: this call runs outside a session.`)
        await assertTeamMember(user.id, teamId)
        if (!access.full) assertTeamFullyGranted(access, teamId)
        let parsedName = eventNameSchema.parse(name)
        // #EXP-2860: a protection change is reported by the change itself.
        if (PROTECTION_EVENTS.includes(parsedName)) throw new Error(`${parsedName} is the server's own event`)
        const parsedPayload = eventPayloadSchema.parse(payload ?? {})
        // #VAPP-347 (express-events.json `emitName`): an app that declares
        // `events` emits only those, as `app.<slug>.<name>`.
        const viaApp = viaAppOf(request)
        if (viaApp) {
          const [app] = await db.select({ slug: apps.slug, teamId: apps.teamId, express: apps.express, expressDraft: apps.expressDraft }).from(apps).where(and(eq(apps.id, viaApp), isNull(apps.deletedAt))).limit(1)
          const bodyOf = (env: unknown) => (env && typeof env === `object` ? ((env as { body?: Record<string, unknown> }).body ?? {}) : {})
          if (app && app.teamId === teamId) {
            // The published version's events, else the editor's draft's (its preview).
            let named = emitName({ slug: app.slug, body: bodyOf(app.express), name: parsedName, payload: parsedPayload })
            if (`error` in named && named.error === `undeclaredEvent` && app.expressDraft) named = emitName({ slug: app.slug, body: bodyOf(app.expressDraft), name: parsedName, payload: parsedPayload })
            if (`error` in named) throw new Error(named.error === `undeclaredEvent` ? `undeclaredEvent: ${app.slug} declares no event ${JSON.stringify(parsedName)} (the package's events)` : `badPayload at ${named.path || `/`}: the payload does not hold ${parsedName}'s payloadSchema`)
            parsedName = named.name
          }
        }
        const event = await db.transaction((tx) =>
          emitEventInTx(tx, {
            teamId,
            name: parsedName,
            payload: parsedPayload,
            emittedBy: own ? { sessionId: own.id } : { userId: user.id },
          })
        )
        // #FEED-365 (agent-settings.json `triggerFailures`): the woken agent
        // says its trigger's run failed.
        if (own && parsedName === TRIGGER_EVENT.failed) await noteReportedFailure(own.id, parsedPayload)
        return ok({ id: event.id, name: event.name, createdAt: event.createdAt })
      } catch (e) {
        return err(e)
      }
    }
  )



  server.registerTool(
    `exponential_events_list`,
    {
      annotations: READ_ONLY,
      description: `List a team's recent events, newest first: id, name, payload, emitter (session, user or server), createdAt. name filters to one event name. teamId defaults to your session's.`,
      inputSchema: strictInput({
        teamId: uuidString.optional(),
        name: z.string().min(1).max(128).optional(),
        ...pageInput,
      }),
    },
    async ({ teamId: namedTeam, name, limit, offset }) => {
      try {
        const own = await loadCallerSession()
        const teamId = namedTeam ?? own?.teamId
        if (!teamId) throw new Error(`Pass teamId: this call runs outside a session.`)
        await assertTeamMember(user.id, teamId)
        if (!access.full) assertTeamVisible(access, teamId)
        const rows = await db
          .select({
            id: events.id,
            name: events.name,
            payload: events.payload,
            emittedBy: events.emittedBy,
            sessionId: events.sessionId,
            userId: events.userId,
            createdAt: events.createdAt,
          })
          .from(events)
          .where(and(eq(events.teamId, teamId), name ? eq(events.name, name) : undefined))
          .orderBy(desc(events.createdAt), desc(events.seq))
          .limit(limit ?? 50)
          .offset(offset ?? 0)
        return ok({ events: rows })
      } catch (e) {
        return err(e)
      }
    }
  )
}
