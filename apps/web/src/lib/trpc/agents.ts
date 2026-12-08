import { assertOutsideSpace } from "@/lib/spaces/context"
import { endSpacesInTx, finishEndedSpaces, spaceIdsOf, type EndedSpace } from "@/lib/spaces/end"
import { isSpaceDeviceId } from "@/lib/spaces/grant"
import { z } from "zod"
import { TRPCError } from "@trpc/server"
import { and, asc, eq, inArray, isNull, or, sql, type SQL } from "drizzle-orm"
import {
  AGENT_INSTRUCTIONS_MAX_BYTES,
  MAX_AGENT_TRIGGERS,
  SKILLS_PER_SESSION_MAX,
  agentFacetsSchema,
  agentTriggerKindValues,
  agentTriggersSchema,
  boardIconSchema,
  hexColorSchema,
  type AgentTrigger,
  type AgentVoice,
  type agentTriggersSchema as AgentTriggersSchema,
} from "@exp/db-schema/domain"
import { router, authedProcedure, generateTxId } from "@/lib/trpc"
import { assertSkillsInTeam } from "@/lib/skills-guard"
import { mergedAgentPick } from "@/lib/agents/team-picks"
import { db } from "@/db/connection"
import { appTriggerIssues, keepUnknownKinds, mergeTriggerWrite, TRIGGER_ISSUE_MESSAGES } from "@/lib/agents/app-triggers"
import {
  agents,
  apps,
  attachments,
  devices,
  messages,
  repositories,
  sessions,
  teams,
  type Agent,
  type DeviceAgentAccounts,
} from "@/db/schema"
import { assertTeamMember, assertTeamOwner, getTeamMember, getUserTeamIds } from "@/lib/auth/membership"
import { conversationInTx, loadAgentForUser } from "@/lib/agents/conversation"
import { restampTreesInTx } from "@/lib/agents/group-chat"
import { getSteerRelayConfig, relayPostNudge } from "@/lib/steer"
import { relayKillDeletedBestEffort, treeKillTargets } from "@/lib/sessions/lifecycle"
import {
  assertMcpServersInTeam,
  assertRunnerVocabulary,
  resolveSessionDevice,
  resolveSessionDeviceInTx,
} from "@/lib/sessions/send"
import { startSandboxed } from "@/lib/sessions/sandbox"
import {
  AGENT_MCP_ROW,
  AGENT_VOICE,
  AGENT_VOICE_WAKE_COPY,
  ASSISTANT_COPY,
  COORDINATOR_COPY,
  LEAD_COPY,
  wakePhraseClash,
  wakePhraseOf,
  type WakeAgentLike,
} from "@exp/domain-contract/agent-settings"
import { VOICE_LANGUAGES, wakePhraseError } from "@exp/etalk/voice"
import { checkedAgentTriggers, ensureAssistant, syncVoiceMirror } from "@/lib/agents/assistant"
import { AGENT_REPOSITORY_COPY } from "@exp/domain-contract/agent-settings"
import { clearFailuresSql, reenabledTriggerIds } from "@/lib/agents/trigger-failures"
import { endPrivateConversationsInTx } from "@/lib/agents/group-chat"
import { KILL_REASONS } from "@/lib/sessions/end-reasons"

// NEW-2: team AGENTS = definition rows (Settings → Agents; owner writes,
// members read the synced `agents` shape). An agent runs as conversation
// sessions (`lib/agents/conversation.ts`); the server fires its triggers
// (`lib/agents/triggers.ts`). Message one with `sessions.send({agentId})`.

const uuid = z.string().uuid()
const agentSkillIdsSchema = z.array(uuid).max(SKILLS_PER_SESSION_MAX)
// #EXP-1793 (agent-settings.json `mcpRow.max`): the send's own cap.
export const agentMcpServerIdsSchema = z.array(uuid).max(AGENT_MCP_ROW.max)

// #EXP-1847: `agents.update {voice}`. The wake phrase follows voice.json's
// letter rule; the clip is written only by /api/agents/{id}/voice-clip.
export const agentVoicePatchSchema = z
  .strictObject({
    language: z.enum(VOICE_LANGUAGES.map((language) => language.value) as [`en`, `de`]).nullable().optional(),
    transcript: z.string().max(AGENT_VOICE.limits.transcript).nullable().optional(),
    wakePhrase: z
      .string()
      .max(AGENT_VOICE.limits.wakePhrase)
      .nullable()
      .optional()
      .superRefine((value, ctx) => {
        const problem = value ? wakePhraseError(value) : null
        if (problem) ctx.addIssue({ code: `custom`, message: problem })
      }),
  })

/** The stored voice after a patch: a null key is removed, an absent one kept. */
export function mergeAgentVoice(current: AgentVoice, patch: z.infer<typeof agentVoicePatchSchema>): AgentVoice {
  const next: Record<string, unknown> = { ...current }
  for (const [key, value] of Object.entries(patch)) {
    if (value === undefined) continue
    if (value === null || value === ``) delete next[key]
    else next[key] = value
  }
  return next as AgentVoice
}

/** #EXP-1935: `mergeAgentVoice`'s rule as ONE SQL expression over the stored column
 *  (`(voice - removed keys) || set keys`), so a clip the upload route wrote
 *  since this save read the agent is kept. */
export function agentVoicePatchSql(patch: z.infer<typeof agentVoicePatchSchema>): SQL {
  const set: Record<string, unknown> = {}
  let stored = sql`coalesce(${agents.voice}, '{}'::jsonb)`
  for (const [key, value] of Object.entries(patch)) {
    if (value === undefined) continue
    if (value === null || value === ``) stored = sql`${stored} - ${key}::text`
    else set[key] = value
  }
  return sql`(${stored}) || ${JSON.stringify(set)}::jsonb`
}

// A team agent's phrase is its own or `Hey {name}`: no member field counts.
const NO_MEMBER_VOICE = { language: ``, voiceFile: ``, voiceTranscript: ``, wakePhrase: `` }

/** #EXP-1859 (agent-settings.json `voice.wake`, OWNERS' PHRASE): the refusal
 *  of a team agent's PHRASE write whose resulting wake phrase (a cleared one
 *  = `Hey {name}`) CHANGED and sounds like another team agent's of the same
 *  team; null = fine. Assistants never count. A rename is never refused
 *  (owner's plan: a clash it causes is settled at the match, the closest
 *  phrase wins and a tie wakes nobody). */
export function agentWakeClash(
  agent: WakeAgentLike,
  change: { voice: AgentVoice },
  teamAgents: readonly WakeAgentLike[]
): string | null {
  if (agent.role === `assistant`) return null
  const before = wakePhraseOf(agent, NO_MEMBER_VOICE)
  const after = wakePhraseOf({ ...agent, voice: change.voice }, NO_MEMBER_VOICE)
  if (after === before) return null
  const clash = wakePhraseClash(after, agent.id, teamAgents)
  return clash ? AGENT_VOICE_WAKE_COPY.errors.wakeClash.replace(`{agent}`, clash) : null
}

/** Agent triggers as stored: every trigger carries an id (minted here). */
export function withTriggerIds(triggers: z.infer<typeof AgentTriggersSchema>): AgentTrigger[] {
  return mergeTriggerWrite([], triggers)
}

/** #EXP-1829: the live app an agent belongs to (its HEAD package), if any. */
async function appOfAgent(agentId: string): Promise<{ id: string; createdBy: string | null; head: unknown } | null> {
  const [row] = await db
    .select({ id: apps.id, createdBy: apps.createdBy, package: apps.package, draftPackage: apps.draftPackage })
    .from(apps)
    .where(and(eq(apps.agentId, agentId), isNull(apps.deletedAt)))
    .limit(1)
  return row ? { id: row.id, createdBy: row.createdBy, head: row.draftPackage ?? row.package ?? {} } : null
}

/** #EXP-1829: a trigger list the agent may hold (app kinds and `run` on an
 *  app's agent, checked against the app's head package). */
export function assertTriggersFit(triggers: readonly AgentTrigger[], app: { head: unknown } | null): void {
  const issues = appTriggerIssues(triggers, app ? app.head : null)
  if (issues.length === 0) return
  const words = issues.slice(0, 5).map((issue) => `triggers[${issue.index}]: ${TRIGGER_ISSUE_MESSAGES[issue.code] ?? `invalid (${issue.code})`}`)
  throw new TRPCError({ code: `BAD_REQUEST`, message: words.join(`; `) })
}

export async function loadOwnedAgent(userId: string, id: string): Promise<Agent> {
  const agent = await loadAgentForUser(userId, id)
  // S-3: an Assistant is its member's alone (agent-settings.json
  // `assistant`); a team agent is the team owners'.
  if (agent.role === `assistant`) {
    if (agent.ownerId !== userId) throw new TRPCError({ code: `NOT_FOUND`, message: `Agent not found` })
    return agent
  }
  // #EXP-1829: an app's agent is also its app's creator's to manage (the
  // app's triggers live on it).
  const app = await appOfAgent(agent.id)
  if (app?.createdBy && app.createdBy === userId) return agent
  await assertTeamOwner(userId, agent.teamId)
  return agent
}

/** #FEED-365 (agent-settings.json `repository`): a repository of the team. */
async function assertAgentRepository(
  tx: { select: typeof import("@/db/connection").db.select },
  teamId: string,
  repositoryId: string
): Promise<void> {
  const [row] = await tx
    .select({ id: repositories.id })
    .from(repositories)
    .where(and(eq(repositories.id, repositoryId), eq(repositories.teamId, teamId)))
    .limit(1)
  if (!row) throw new TRPCError({ code: `BAD_REQUEST`, message: AGENT_REPOSITORY_COPY.notInTeam })
}

/** The agent's conversation sessions (one per member). */
async function conversationIds(tx: { select: typeof import("@/db/connection").db.select }, agentId: string) {
  const rows = await tx
    .select({ id: sessions.id })
    .from(sessions)
    .where(and(eq(sessions.agentId, agentId), isNull(sessions.parentId)))
  return rows.map((row) => row.id)
}

/** S-3: the login an agent runs on, checked against its device's report.
 *  A named profile the device does not have falls back to the device's
 *  ACTIVE profile (else none = the device's own default); a device that
 *  reported no profiles for the agent is unknowable and keeps the name. */
export function reconcileAgentAccount(
  account: string | null,
  cli: string | null,
  accounts: DeviceAgentAccounts | null | undefined
): string | null {
  const profiles = accounts?.[cli ?? `claude`]?.profiles ?? []
  if (!account || profiles.length === 0) return account
  if (profiles.some((profile) => profile.id === account)) return account
  return profiles.find((profile) => profile.active)?.id ?? null
}

/** The device's per-agent logins as its owner's row reports them; null when
 *  the caller may no longer see the machine (nothing to check against). */
async function deviceAgentAccounts(
  tx: Parameters<typeof resolveSessionDeviceInTx>[0],
  ownerId: string | null,
  deviceId: string
): Promise<DeviceAgentAccounts | null> {
  if (!ownerId) return null
  const [row] = await tx
    .select({ agentAccounts: devices.agentAccounts })
    .from(devices)
    .where(and(eq(devices.deviceId, deviceId), eq(devices.userId, ownerId)))
    .limit(1)
  return row?.agentAccounts ?? null
}

/** #EXP-2161: `agents.update` naming a space or another account's machine for the Assistant. */
export const SPACE_PICK_REFUSAL = `Your Assistant runs on your own devices; a team device is picked with memberSpaces.request`

export const agentsRouter = router({
  /** Member read: the team's agents (MCP `agents_list`; clients sync the
   *  shape). S-3: the caller's own Assistant + the team agents, never
   *  another member's Assistant (`visibleAgent`: not theirs to pick). */
  list: authedProcedure.input(z.object({ teamId: uuid })).query(async ({ ctx, input }) => {
    const userId = ctx.session.user.id
    await assertTeamMember(userId, input.teamId)
    const rows = await ctx.db
      .select({
        id: agents.id,
        teamId: agents.teamId,
        name: agents.name,
        icon: agents.icon,
        color: agents.color,
        triggers: agents.triggers,
        deviceId: agents.deviceId,
        cli: agents.cli,
        account: agents.account,
        model: agents.model,
        ownerId: agents.ownerId,
        role: agents.role,
        sortOrder: agents.sortOrder,
        instructionsUpdatedAt: agents.instructionsUpdatedAt,
        // #EXP-2583: its runs (server-only columns).
        lastRunAt: agents.lastRunAt,
        runCount: agents.runCount,
        createdAt: agents.createdAt,
        updatedAt: agents.updatedAt,
      })
      .from(agents)
      .where(
        and(eq(agents.teamId, input.teamId), or(eq(agents.role, `agent`), eq(agents.ownerId, userId)))
      )
      .orderBy(asc(agents.sortOrder), asc(agents.name))
    // #EXP-1735 (agent-settings.json `lead`): the team's lead Assistant is
    // named with `lead: true` (another member's is listed by id, name and
    // owner only) so every member's Assistant knows whom it reports to.
    const lead = await teamLead(ctx.db, input.teamId)
    const listed = rows.map((row) => ({ ...row, lead: row.id === lead?.agentId }))
    if (lead && !rows.some((row) => row.id === lead.agentId)) {
      listed.push({ id: lead.agentId, teamId: input.teamId, name: lead.name, ownerId: lead.userId, role: `assistant`, lead: true } as (typeof listed)[number])
    }
    return { agents: listed }
  }),

  /** #EXP-1735 (agent-settings.json `lead`): the team's lead Assistant and
   *  its member (the Team settings row's value), or null. */
  lead: authedProcedure.input(z.object({ teamId: uuid })).query(async ({ ctx, input }) => {
    await assertTeamMember(ctx.session.user.id, input.teamId)
    const lead = await teamLead(ctx.db, input.teamId)
    return { lead: lead ? { agentId: lead.agentId, userId: lead.userId } : null }
  }),

  /** #EXP-1735 (agent-settings.json `lead`): the team's owners make one
   *  member's Assistant the team's lead (created on first use; null =
   *  none) and open its conversation, where the other members' Assistants'
   *  asks and reports land (bus.ts `leadOf`). */
  setLeadAssistant: authedProcedure
    .input(z.object({ teamId: uuid, userId: z.string().min(1).nullable() }))
    .mutation(async ({ ctx, input }) => {
      try {
        await assertTeamOwner(ctx.session.user.id, input.teamId)
      } catch {
        throw new TRPCError({ code: `FORBIDDEN`, message: LEAD_COPY.refusedOwner })
      }
      if (input.userId && !(await getTeamMember(input.userId, input.teamId))) {
        throw new TRPCError({ code: `BAD_REQUEST`, message: LEAD_COPY.refusedMember })
      }
      const lead = input.userId ? await ensureAssistant(input.userId, input.teamId) : null
      if (input.userId && !lead) throw new TRPCError({ code: `BAD_REQUEST`, message: LEAD_COPY.noAssistant })
      let host: { ownerId: string; deviceId: string } | null = null
      const result = await ctx.db.transaction(async (tx) => {
        const txid = await generateTxId(tx)
        await tx
          .update(teams)
          .set({ leadAssistantId: lead?.id ?? null, updatedAt: new Date() })
          .where(eq(teams.id, input.teamId))
        // The lead replaces the coordinator (#EXP-1730 phase B drops the
        // role): a lead pick sends the team's coordinator back to a team
        // agent in the same write, so old clients' Coordinator row reads None.
        if (lead) {
          await tx
            .update(agents)
            .set({ role: `agent`, updatedAt: new Date() })
            .where(and(eq(agents.teamId, input.teamId), eq(agents.role, `coordinator`)))
        }
        if (lead) {
          // Its conversation is where the reports land: open it now (best
          // effort: a device that cannot run it leaves it for first use).
          try {
            host = (await tx.transaction(async (inner) => conversationInTx(inner, lead, lead.ownerId))).created
          } catch (error) {
            console.warn(`[agents.setLeadAssistant] conversation of ${lead.id} not opened:`, error)
          }
        }
        return { txid }
      })
      const config = getSteerRelayConfig()
      const opened = host as { ownerId: string; deviceId: string } | null
      if (config && opened) void relayPostNudge(config, opened.ownerId, opened.deviceId)
      return result
    }),

  /** S-3 / #EXP-1984: the caller's ONE Assistant (their personal team),
   *  created on first use (null while they have no device to run it on).
   *  `teamId` (old clients send it) is a membership check only. */
  ensureAssistant: authedProcedure.input(z.object({ teamId: uuid.optional() }).optional()).mutation(async ({ ctx, input }) => {
    const agent = await ensureAssistant(ctx.session.user.id, input?.teamId ?? null)
    if (!agent) return { agent: null }
    const { triggerState: _state, ...rest } = agent
    return { agent: rest }
  }),

  /** #EXP-1717 (agent-settings.json `coordinator`): the team's owners make
   *  one team agent its coordinator (null = none); the previous one goes
   *  back to a team agent in the same write. */
  setCoordinator: authedProcedure
    .input(z.object({ teamId: uuid, agentId: uuid.nullable() }))
    .mutation(async ({ ctx, input }) => {
      try {
        await assertTeamOwner(ctx.session.user.id, input.teamId)
      } catch {
        throw new TRPCError({ code: `FORBIDDEN`, message: COORDINATOR_COPY.refusedOwner })
      }
      return ctx.db.transaction(async (tx) => {
        const txid = await generateTxId(tx)
        // One coordinator per team: concurrent picks serialize on the team row
        // (no partial unique index: an enum value added by a migration can't
        // be used in the same migration transaction).
        await tx.select({ id: teams.id }).from(teams).where(eq(teams.id, input.teamId)).for(`update`)
        if (input.agentId) {
          const [agent] = await tx
            .select({ teamId: agents.teamId, role: agents.role })
            .from(agents)
            .where(eq(agents.id, input.agentId))
            .limit(1)
          if (!agent || agent.teamId !== input.teamId || agent.role === `assistant`) {
            throw new TRPCError({ code: `BAD_REQUEST`, message: COORDINATOR_COPY.refusedAgent })
          }
        }
        await tx
          .update(agents)
          .set({ role: `agent`, updatedAt: new Date() })
          .where(and(eq(agents.teamId, input.teamId), eq(agents.role, `coordinator`)))
        if (input.agentId) {
          await tx
            .update(agents)
            .set({ role: `coordinator`, updatedAt: new Date() })
            .where(eq(agents.id, input.agentId))
        }
        return { txid }
      })
    }),

  /** Member read: the row with its server-only instructions. */
  get: authedProcedure.input(z.object({ id: uuid })).query(async ({ ctx, input }) => {
    const agent = await loadAgentForUser(ctx.session.user.id, input.id)
    const { triggerState: _state, ...rest } = agent
    return { agent: rest }
  }),

  create: authedProcedure
    .input(
      agentFacetsSchema.extend({
        teamId: uuid,
        skillIds: agentSkillIdsSchema.optional(),
        mcpServerIds: agentMcpServerIdsSchema.optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      await assertTeamOwner(userId, input.teamId)
      const model = input.model || null
      assertRunnerVocabulary({ cli: input.cli, ...(model ? { model } : {}) })
      return ctx.db.transaction(async (tx) => {
        const txid = await generateTxId(tx)
        // The agent runs on the owner's device (own, or shared with the
        // team), read under the machine's share lock (#EXP-1259).
        await resolveSessionDeviceInTx(tx, userId, input.teamId, input.deviceId)
        if (input.repositoryId) await assertAgentRepository(tx, input.teamId, input.repositoryId)
        const skillIds = (await assertSkillsInTeam(tx, input.teamId, input.skillIds)) ?? []
        const mcpServerIds = (await assertMcpServersInTeam(tx, input.teamId, input.mcpServerIds)) ?? []
        const [agent] = await tx
          .insert(agents)
          .values({
            teamId: input.teamId,
            name: input.name,
            icon: input.icon ?? null,
            color: input.color ?? null,
            instructions: input.instructions,
            // #EXP-1383 (chats.json `agentHint`): the text's birth.
            instructionsUpdatedAt: new Date(),
            triggers: (() => {
              const triggers = withTriggerIds(checkedAgentTriggers(`agent`, input.triggers))
              assertTriggersFit(triggers, null)
              return triggers
            })(),
            deviceId: input.deviceId,
            cli: input.cli ?? null,
            account: input.account ?? null,
            model,
            skillIds,
            mcpServerIds,
            repositoryId: input.repositoryId ?? null,
            ownerId: userId,
          })
          .returning()
        return { agent: agent!, txid }
      })
    }),

  update: authedProcedure
    .input(
      z.object({
        id: uuid,
        name: agentFacetsSchema.shape.name.optional(),
        icon: boardIconSchema.nullable().optional(),
        color: hexColorSchema.nullable().optional(),
        // NOT the facet schema's (its `.default('')` would wipe the
        // instructions on every update that leaves them out).
        instructions: z.string().max(AGENT_INSTRUCTIONS_MAX_BYTES).optional(),
        triggers: agentTriggersSchema.optional(),
        // #EXP-1829: the trigger kinds this writer shows (absent = an older
        // client: schedule + event); stored triggers of other kinds that
        // `triggers` leaves out are kept.
        triggerKinds: z.array(z.enum(agentTriggerKindValues)).optional(),
        // #EXP-1849: `` empties an app agent's slot (each member's own device).
        deviceId: z.string().max(128).optional(),
        cli: z.string().min(1).max(16).optional(),
        account: z.string().min(1).max(64).nullable().optional(),
        model: z.string().max(64).nullable().optional(),
        sortOrder: z.number().finite().optional(),
        // #EXP-1656: the skills every run of the agent starts with.
        skillIds: agentSkillIdsSchema.optional(),
        // #EXP-1793: the team MCP servers every run of the agent starts with.
        mcpServerIds: agentMcpServerIdsSchema.optional(),
        // #EXP-1988 (agent-settings.json `assistant.teamPicks`): the team
        // whose picks `skillIds` / `mcpServerIds` replace (a section of
        // Settings › Assistant); unset = the agent's own team and the teams
        // the written ids name (`mergeTeamPicks`).
        pickTeamId: uuid.optional(),
        // #EXP-1847 (agent-settings.json `voice`): the agent's own voice; a
        // key set to null clears it (the clip has its own route).
        voice: agentVoicePatchSchema.optional(),
        // #FEED-365 (agent-settings.json `repository`): where its
        // conversations start (null = a scratch dir); a team agent's only.
        repositoryId: z.string().uuid().nullable().optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      let agent = await loadOwnedAgent(userId, input.id)
      // #EXP-2161 (member-space.json, PICKING): only `memberSpaces.request`
      // puts the Assistant on a space; a space's own key moves it nowhere.
      if (input.deviceId !== undefined && input.deviceId !== agent.deviceId) {
        assertOutsideSpace()
        if (isSpaceDeviceId(input.deviceId)) throw new TRPCError({ code: `BAD_REQUEST`, message: SPACE_PICK_REFUSAL })
      }
      const voice = input.voice === undefined ? undefined : agentVoicePatchSql(input.voice)
      // #EXP-1835: the Check in rule (an old Assistant write is tagged).
      // #EXP-1829: a kept trigger keeps its prompt/run/preset unless the
      // write names them; kinds the writer does not show are kept; app kinds
      // and runs only on an app's agent.
      const triggers =
        input.triggers === undefined
          ? undefined
          : keepUnknownKinds(agent.triggers, mergeTriggerWrite(agent.triggers, checkedAgentTriggers(agent.role, input.triggers)), input.triggerKinds)
      if (triggers && triggers.length > MAX_AGENT_TRIGGERS) {
        throw new TRPCError({ code: `BAD_REQUEST`, message: `an agent holds at most ${MAX_AGENT_TRIGGERS} triggers` })
      }
      if (triggers) assertTriggersFit(triggers, await appOfAgent(agent.id))
      // #EXP-1439: the Assistant's prompt is built in. An old client resends
      // the stored text unchanged on every save; only an EDIT is refused.
      if (agent.role === `assistant` && input.instructions !== undefined && input.instructions !== agent.instructions) {
        throw new TRPCError({ code: `BAD_REQUEST`, message: ASSISTANT_COPY.promptFixed })
      }
      // #EXP-1859: a team agent's new wake phrase may not sound like another
      // team agent's of the same team (only a write of the phrase is checked).
      if (agent.role !== `assistant` && input.voice?.wakePhrase !== undefined) {
        const teamAgents = await db
          .select({ id: agents.id, role: agents.role, name: agents.name, voice: agents.voice })
          .from(agents)
          .where(eq(agents.teamId, agent.teamId))
        const clash = agentWakeClash(agent, { voice: mergeAgentVoice(agent.voice ?? {}, input.voice) }, teamAgents)
        if (clash) throw new TRPCError({ code: `BAD_REQUEST`, message: clash })
      }
      const cli = input.cli ?? agent.cli ?? undefined
      // The model comes from the CLI's vocabulary like a send's; a blank (an
      // old client's "CLI default") = unset, never stored.
      const model = input.model === undefined ? undefined : input.model || null
      if (model || input.cli) assertRunnerVocabulary({ cli, ...(model ?? agent.model ? { model: (model ?? agent.model)! } : {}) })
      // A new device re-stamps every conversation's visibility (its device's
      // share decides it) and hands them over: queued again, the new device
      // boots them, the old one drops rows that no longer name it.
      // #EXP-1849: an app agent's device is the app's AGENT SLOT: empty
      // (each member's own device) or a device shared with the team.
      const appAgent = (await appOfAgent(agent.id)) !== null
      if (input.deviceId === `` && !appAgent) throw new TRPCError({ code: `BAD_REQUEST`, message: `Pick a device` })
      const clearSlot = appAgent && input.deviceId === `` && agent.deviceId !== ``
      // #FEED-365: only a team agent has a repository.
      const repositoryChange = input.repositoryId !== undefined && input.repositoryId !== (agent.repositoryId ?? null)
      if (repositoryChange && agent.role === `assistant`) throw new TRPCError({ code: `BAD_REQUEST`, message: AGENT_REPOSITORY_COPY.assistantRefused })
      if (repositoryChange && appAgent) throw new TRPCError({ code: `BAD_REQUEST`, message: AGENT_REPOSITORY_COPY.appRefused })
      const repositoryEnded: string[] = []
      let endedSpaces: EndedSpace[] = []
      const result = await ctx.db.transaction(async (tx) => {
        const txid = await generateTxId(tx)
        const now = new Date()
        // #EXP-2161: a `memberSpaces.request` may have moved it since it was
        // read: the device it leaves is the one it has NOW.
        const [fresh] = await tx.select().from(agents).where(eq(agents.id, agent.id)).for(`no key update`)
        if (!fresh) throw new TRPCError({ code: `NOT_FOUND`, message: `Agent not found` })
        agent = fresh
        // #EXP-1259: the new device is read under its share lock.
        const moved =
          input.deviceId !== undefined && input.deviceId !== `` && input.deviceId !== agent.deviceId
            ? await resolveSessionDeviceInTx(tx, userId, agent.teamId, input.deviceId)
            : null
        if (moved && agent.role === `assistant`) {
          if (moved.ownerId !== userId) throw new TRPCError({ code: `BAD_REQUEST`, message: SPACE_PICK_REFUSAL })
          // #EXP-2161: away from a space ends it.
          if (isSpaceDeviceId(agent.deviceId)) {
            endedSpaces = await endSpacesInTx(tx, await spaceIdsOf(tx, eq(devices.userId, userId)), `picked`)
          }
        }
        if (moved && appAgent && !moved.shared) {
          throw new TRPCError({ code: `BAD_REQUEST`, message: `An app's agent runs on a device shared with the team, or on each member's own` })
        }
        // #EXP-1849: with an empty slot each member's app root keeps its own
        // device and runner; only skills and MCP servers follow the agent.
        const slotless = appAgent && (clearSlot || (!moved && agent.deviceId === ``))
        // S-3: the login is re-checked on every save against the device the
        // agent runs on, and the conversations take the SAME value, so the
        // definition and its sessions never drift apart (a profile the
        // device lacks falls back to its active one).
        const deviceId = moved ? input.deviceId! : agent.deviceId
        const ownerId = moved
          ? moved.ownerId
          : await resolveSessionDevice(userId, agent.teamId, deviceId, tx, { space: agent.role === `assistant` }).then(
              (device) => device.ownerId,
              () => null
            )
        const account = reconcileAgentAccount(
          input.account !== undefined ? input.account : agent.account,
          cli ?? null,
          await deviceAgentAccounts(tx, ownerId, deviceId)
        )
        // Only an explicit pick or a reconcile CHANGE writes the login: a
        // rename / toggle / reorder never undoes a device-reported rotation
        // of a conversation's account (EXP-849).
        const accountWrite = input.account !== undefined || account !== agent.account ? { account } : {}
        // #EXP-1984: an Assistant (personal team) picks among the rows of
        // every team of its member; a team agent among its own team's.
        const pickTeams = agent.role === `assistant` ? await getUserTeamIds(agent.ownerId) : [agent.teamId]
        // #EXP-1988: a write names one team's picks (`pickTeamId`) or merges
        // per team (`mergeTeamPicks`): another team's picks stay.
        if (input.pickTeamId && !pickTeams.includes(input.pickTeamId)) {
          throw new TRPCError({ code: `BAD_REQUEST`, message: `Not a team of this agent` })
        }
        const writeTeams = input.pickTeamId ? [input.pickTeamId] : pickTeams
        const pickTeamId = input.pickTeamId ?? null
        // Read under the row lock: two sections saving at once both land.
        const [current] =
          input.skillIds !== undefined || input.mcpServerIds !== undefined
            ? await tx
                .select({ skillIds: agents.skillIds, mcpServerIds: agents.mcpServerIds })
                .from(agents)
                .where(eq(agents.id, agent.id))
                .for(`update`)
            : [agent]
        const skillIds =
          input.skillIds === undefined
            ? undefined
            : await mergedAgentPick(tx, `skills`, {
                existing: current?.skillIds ?? agent.skillIds,
                written: (await assertSkillsInTeam(tx, writeTeams, input.skillIds)) ?? [],
                pickTeamId,
                agentTeamId: agent.teamId,
              })
        const mcpServerIds =
          input.mcpServerIds === undefined
            ? undefined
            : await mergedAgentPick(tx, `mcp`, {
                existing: current?.mcpServerIds ?? agent.mcpServerIds,
                written: (await assertMcpServersInTeam(tx, writeTeams, input.mcpServerIds)) ?? [],
                pickTeamId,
                agentTeamId: agent.teamId,
              })
        if (repositoryChange && input.repositoryId) await assertAgentRepository(tx, agent.teamId, input.repositoryId)
        // #FEED-365: a trigger switched back on starts with a clean count.
        const reenabled = triggers ? reenabledTriggerIds(agent.triggers ?? [], triggers) : []
        const [updated] = await tx
          .update(agents)
          .set({
            ...(input.name !== undefined ? { name: input.name } : {}),
            ...(input.icon !== undefined ? { icon: input.icon } : {}),
            ...(input.color !== undefined ? { color: input.color } : {}),
            // #EXP-1383: only a CHANGED text re-stamps (a rename, a trigger
            // toggle or a device pick never does).
            ...(input.instructions !== undefined && input.instructions !== agent.instructions
              ? { instructions: input.instructions, instructionsUpdatedAt: now }
              : {}),
            ...(triggers !== undefined ? { triggers } : {}),
            ...(input.cli !== undefined ? { cli: input.cli } : {}),
            ...accountWrite,
            ...(model !== undefined ? { model } : {}),
            ...(skillIds !== undefined ? { skillIds } : {}),
            ...(mcpServerIds !== undefined ? { mcpServerIds } : {}),
            ...(voice !== undefined ? { voice } : {}),
            ...(input.sortOrder !== undefined ? { sortOrder: input.sortOrder } : {}),
            ...(moved ? { deviceId: input.deviceId } : clearSlot ? { deviceId: `` } : {}),
            ...(repositoryChange ? { repositoryId: input.repositoryId } : {}),
            ...(reenabled.length > 0 ? { triggerState: clearFailuresSql(reenabled) } : {}),
            updatedAt: now,
          })
          .where(eq(agents.id, agent.id))
          .returning()
        // #FEED-365: a running conversation never moves between a scratch dir
        // and a worktree: every one ends (readable), the next starts there.
        if (repositoryChange) await endPrivateConversationsInTx(tx, agent.id, repositoryEnded, true)
        if (repositoryChange) updated!.groupChatId = null
        const ids = await conversationIds(tx, agent.id)
        // #EXP-2231: a move is a start on the new box: each conversation's
        // sandbox is decided again for its own member (refused, nothing
        // stored, when one would be sandboxed where it cannot be).
        if (moved && ids.length > 0) {
          const members = await tx.select({ userId: sessions.userId }).from(sessions).where(inArray(sessions.id, ids))
          for (const member of members) startSandboxed(moved, member.userId)
        }
        if (ids.length > 0) {
          // The conversations follow the definition: the login + model they
          // resume on and (on a move) the device.
          await tx
            .update(sessions)
            .set({
              ...(slotless ? {} : input.cli !== undefined ? { cli: input.cli } : {}),
              ...(slotless ? {} : accountWrite),
              ...(slotless ? {} : model !== undefined ? { model } : {}),
              // #EXP-1656: and the skills its next launch installs.
              ...(skillIds !== undefined ? { skillIds: skillIds.length > 0 ? skillIds : null } : {}),
              // #EXP-1793: and the MCP servers it resolves (re-read between turns).
              ...(mcpServerIds !== undefined ? { mcpServerIds: mcpServerIds.length > 0 ? mcpServerIds : null } : {}),
              ...(moved
                ? {
                    deviceId: input.deviceId,
                    shared: moved.shared,
                    sandboxed: moved.sandbox?.on ? sql`${sessions.userId} <> ${moved.ownerId}` : false,
                    // A sandboxed session never keeps computer use.
                    ...(moved.sandbox?.on ? { computerUse: sql`${sessions.computerUse} AND ${sessions.userId} = ${moved.ownerId}` } : {}),
                    status: `queued` as const,
                    busy: false,
                    background: false,
                  }
                : {}),
              updatedAt: now,
            })
            .where(inArray(sessions.id, ids))
          if (input.name !== undefined && input.name !== agent.name) {
            // The chats are titled after the agent: a rename follows them,
            // except where a member renamed the chat itself.
            await tx
              .update(sessions)
              .set({ title: input.name, updatedAt: now })
              .where(
                and(
                  inArray(sessions.id, ids),
                  or(sql`coalesce(trim(${sessions.title}), '') = ''`, eq(sessions.title, agent.name))
                )
              )
          }
          // The whole trees' visibility mirrors follow the new device
          // (#EXP-1409 neutral lines, #FEED-177 key wraps).
          if (moved) await restampTreesInTx(tx, ids, moved.shared)
        }
        const { triggerState: _state, ...rest } = updated!
        return { agent: rest, txid }
      })
      await finishEndedSpaces(endedSpaces)
      if (repositoryEnded.length > 0) {
        const { relayKillSessionsBestEffort } = await import(`@/lib/sessions/lifecycle`)
        await relayKillSessionsBestEffort(repositoryEnded, KILL_REASONS.agentRepository).catch(() => {})
      }
      // S-3: the Assistant's device IS the member's voice device.
      if (agent.role === `assistant` && result.agent.deviceId !== agent.deviceId) {
        await syncVoiceMirror(ctx.db, agent.ownerId)
      }
      return result
    }),

  /** Deletes the definition and, by cascade, every conversation with its tree. */
  delete: authedProcedure.input(z.object({ id: uuid })).mutation(async ({ ctx, input }) => {
    const userId = ctx.session.user.id
    const agent = await loadOwnedAgent(userId, input.id)
    if (agent.role === `assistant`) throw new TRPCError({ code: `BAD_REQUEST`, message: ASSISTANT_COPY.deleteRefused })
    const result = await ctx.db.transaction(async (tx) => {
      const txid = await generateTxId(tx)
      const roots = await conversationIds(tx, agent.id)
      const kills = await treeKillTargets(tx, roots)
      if (roots.length > 0) {
        // Message files go back to owner-less uploads (the orphan sweep
        // reclaims their blobs) before the cascade drops the messages.
        await tx
          .update(attachments)
          .set({ messageId: null })
          .where(
            inArray(
              attachments.messageId,
              tx.select({ id: messages.id }).from(messages).where(inArray(messages.rootId, roots))
            )
          )
      }
      await tx.delete(agents).where(eq(agents.id, agent.id))
      return { txid, kills }
    })
    await relayKillDeletedBestEffort(result.kills)
    return { txid: result.txid }
  }),
})

/** #EXP-1735: the team's lead Assistant (`teams.lead_assistant_id`) while
 *  its member is still in the team, with that member's id and its name. */
async function teamLead(
  exec: { select: typeof import("@/db/connection").db.select },
  teamId: string
): Promise<{ agentId: string; userId: string; name: string } | null> {
  const [row] = await exec
    .select({ agentId: agents.id, userId: agents.ownerId, name: agents.name, role: agents.role })
    .from(teams)
    .innerJoin(agents, eq(agents.id, teams.leadAssistantId))
    .where(eq(teams.id, teamId))
    .limit(1)
  if (!row || row.role !== `assistant` || !(await getTeamMember(row.userId, teamId))) return null
  return { agentId: row.agentId, userId: row.userId, name: row.name }
}
