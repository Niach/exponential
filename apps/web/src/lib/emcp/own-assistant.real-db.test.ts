// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, devices, messages, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import type { McpUser } from "./server"

// #EXP-2107 (emcp access.json `ownAssistant`): after the Assistant move its
// conversation sits in the member's personal team, outside every chat's tree
// teams. The chats it started still message, read and watch it (they report
// back to it); nothing else crosses into the personal team. Against the REAL
// migrated Postgres, through the MCP tools as a session's request sees them.

process.env.BETTER_AUTH_SECRET ||= `own-assistant-test-secret-0123456789abcdef`

vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
  notifySessionAsk: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => ({ url: `http://relay.test`, secret: `s` }),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: true }),
}))
vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(
  `SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'sessions' AND column_name = 'scope_team_ids') AS ok`
)
if (!ready.ok) console.info(`[own-assistant.real-db] skipped: ${ready.reason}`)

const { sendSession, TEAM_OUT_OF_SCOPE_MESSAGE, AGENT_TO_ASSISTANT_MESSAGE } = await import(`@/lib/sessions/send`)
const { confineMcpAccessToActingSession } = await import(`@/lib/sessions/acting`)
const { FULL_ACCESS, assertTransfersAllowed, resolveMcpAccessForGrant } = await import(`./scope`)
const { accessForActingSession } = await import(`./gate`)
const { loadSpaceGrant } = await import(`@/lib/spaces/grant`)
const { runInSpace, SPACE_KEY_MESSAGE } = await import(`@/lib/spaces/context`)
const { devicesRouter } = await import(`@/lib/trpc/devices`)
const { composeSessionBrief } = await import(`@/lib/sessions/brief`)
const { registerNounTools, SPACE_TOOL_MESSAGE } = await import(`./nouns`)
const { watchSessions } = await import(`@/lib/sessions/bus`)
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)

type ToolResult = { isError?: boolean; content: Array<{ type: string; text?: string }> }

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function user(): Promise<McpUser> {
  const id = `own-as-${id8()}`
  const email = `${id}@own.test`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${email}, true, false, now(), now())
  `)
  made.users.push(id)
  return { id, email, name: `Tester`, image: null, emailVerified: true, isAdmin: false } as unknown as McpUser
}

async function team(owner: string, kind: `team` | `personal` = `team`): Promise<string> {
  const [row] = await db
    .insert(teams)
    .values({ name: kind === `personal` ? `Personal` : `Team`, slug: `own-${id8()}`, kind, ownerId: kind === `personal` ? owner : null })
    .returning({ id: teams.id })
  made.teams.push(row!.id)
  if (kind === `team`) await db.insert(teamMembers).values({ teamId: row!.id, userId: owner, role: `owner` })
  return row!.id
}

async function world() {
  const me = await user()
  const mate = await user()
  const a = await team(me.id)
  await db.insert(teamMembers).values({ teamId: a, userId: mate.id, role: `member` })
  const personal = await team(me.id, `personal`)
  const matePersonal = await team(mate.id, `personal`)
  invalidateMembershipCaches()
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: me.id, deviceId, label: `mac`, kind: `desktop`, sharedTeamIds: [a] })
  const mateDevice = `dev-${id8()}`
  await db.insert(devices).values({ userId: mate.id, deviceId: mateDevice, label: `box`, kind: `desktop` })
  const [assistant] = await db
    .insert(agents)
    .values({ teamId: personal, name: `Assistant`, instructions: ``, triggers: [], defaults: { deviceId: deviceId, cli: null, account: null, model: null }, ownerId: me.id, role: `assistant` })
    .returning()
  const [mateAssistant] = await db
    .insert(agents)
    .values({ teamId: matePersonal, name: `Assistant`, instructions: ``, triggers: [], defaults: { deviceId: mateDevice, cli: null, account: null, model: null }, ownerId: mate.id, role: `assistant` })
    .returning()
  const [teamAgent] = await db
    .insert(agents)
    .values({ teamId: a, name: `Sloppy`, instructions: ``, triggers: [], defaults: { deviceId: deviceId, cli: null, account: null, model: null }, ownerId: me.id, role: `agent` })
    .returning()
  const conv = (await sendSession({ userId: me.id, input: { agentId: assistant!.id, text: `Hi.` } })).sessionId
  const mateConv = (await sendSession({ userId: mate.id, input: { agentId: mateAssistant!.id, text: `Hi.` } })).sessionId
  // A chat the Assistant started in team A (the worker that reports back).
  const chat = (
    await sendSession({ userId: me.id, callerSessionId: conv, viaMcp: true, input: { teamId: a, text: `Work in A.` } })
  ).sessionId
  return { me, mate, a, personal, deviceId, conv, mateConv, chat, teamAgent: teamAgent! }
}

/** The tools as `userId`'s request speaking for `callerId` sees them. */
async function tools(u: McpUser, callerId: string) {
  const request = new Request(`https://x.test/api/mcp`, { headers: { "x-exp-session-id": callerId } })
  const access = await confineMcpAccessToActingSession(FULL_ACCESS, request, u.id, callerId)
  const handlers = new Map<string, (args: Record<string, unknown>, extra: unknown) => Promise<ToolResult>>()
  const server = {
    registerTool: (name: string, _def: unknown, handler: (args: Record<string, unknown>, extra: unknown) => Promise<ToolResult>) => {
      handlers.set(name, handler)
    },
  }
  registerNounTools(server as never, u, request, access, callerId)
  return async (name: string, args: Record<string, unknown>): Promise<ToolResult> => {
    try {
      return await handlers.get(`exponential_${name}`)!(args, {})
    } catch (e) {
      return { isError: true, content: [{ type: `text`, text: e instanceof Error ? e.message : String(e) }] }
    }
  }
}

const text = (result: ToolResult) => result.content.map((part) => part.text ?? ``).join(``)

describe.skipIf(!ready.ok)(`#EXP-2107 a chat reaches its member's own Assistant`, () => {
  it(`a chat the Assistant started messages, reads and watches its conversation in the personal team`, async () => {
    const w = await world()
    const call = await tools(w.me, w.chat)
    const sent = await call(`sessions_send`, { sessionId: w.conv, text: `Done in A.` })
    expect(sent.isError, text(sent)).toBeFalsy()
    const read = await call(`sessions`, { op: `get`, id: w.conv, messages: 1 })
    expect(read.isError, text(read)).toBeFalsy()
    expect(JSON.parse(text(read)).root.id).toBe(w.conv)
    const watched = await call(`sessions_send`, { wakeOn: [w.conv] })
    expect(watched.isError, text(watched)).toBeFalsy()
    expect(await db.transaction((tx) => watchSessions(tx, w.chat, [w.conv]))).toEqual([w.conv])
    // The core alone (tRPC, the bus) takes it too.
    const core = await sendSession({ userId: w.me.id, callerSessionId: w.chat, viaMcp: true, input: { sessionId: w.conv, text: `Again.` } })
    expect(core.sessionId).toBe(w.conv)
  })

  it(`nothing else crosses into the personal team`, async () => {
    const w = await world()
    const call = await tools(w.me, w.chat)
    const child = await call(`sessions_send`, { parentId: w.conv, text: `A child there.` })
    expect(child.isError).toBe(true)
    const root = await call(`sessions_send`, { teamId: w.personal, deviceId: w.deviceId, text: `A chat there.` })
    expect(root.isError).toBe(true)
    await expect(
      sendSession({ userId: w.me.id, callerSessionId: w.chat, viaMcp: true, input: { parentId: w.conv, text: `Child.` } })
    ).rejects.toThrow(TEAM_OUT_OF_SCOPE_MESSAGE)
  })

  it(`#EXP-2586 an owned team agent in the Assistant's scope messages it, as its own input`, async () => {
    const w = await world()
    const agentConv = (await sendSession({ userId: w.me.id, input: { agentId: w.teamAgent.id, text: `Hi.` } })).sessionId
    const call = await tools(w.me, agentConv)
    const sent = await call(`sessions_send`, { sessionId: w.conv, text: `Triage done.` })
    expect(sent.isError, text(sent)).toBeFalsy()
    const [row] = await db
      .select({ authorKind: messages.authorKind, authorSessionId: messages.authorSessionId })
      .from(messages)
      .where(and(eq(messages.sessionId, w.conv), eq(messages.body, `Triage done.`)))
    // The agent session's own input (like a child's report), never the member's turn.
    expect(row).toMatchObject({ authorKind: `agent`, authorSessionId: agentConv })
    const core = await sendSession({ userId: w.me.id, callerSessionId: agentConv, viaMcp: true, input: { sessionId: w.conv, text: `Core.` } })
    expect(core.sessionId).toBe(w.conv)
  })

  it(`#EXP-2586 it never reads, watches, answers, stops or starts there`, async () => {
    const w = await world()
    const agentConv = (await sendSession({ userId: w.me.id, input: { agentId: w.teamAgent.id, text: `Hi.` } })).sessionId
    const call = await tools(w.me, agentConv)
    for (const [name, args] of [
      [`sessions`, { op: `get`, id: w.conv }],
      [`sessions_send`, { sessionId: w.conv, stop: true }],
      [`sessions_send`, { sessionId: w.conv, text: `Switch.`, model: `opus` }],
    ] as const) {
      const out = await call(name, args)
      expect(out.isError, `${name} ${JSON.stringify(args)}`).toBe(true)
      expect(text(out)).toContain(AGENT_TO_ASSISTANT_MESSAGE)
    }
    expect((await call(`sessions_send`, { parentId: w.conv, text: `A child there.` })).isError).toBe(true)
    await expect(
      sendSession({ userId: w.me.id, callerSessionId: agentConv, viaMcp: true, input: { sessionId: w.conv, text: `Pick.`, effort: `high` } })
    ).rejects.toThrow(AGENT_TO_ASSISTANT_MESSAGE)
    expect(await db.transaction((tx) => watchSessions(tx, agentConv, [w.conv]))).toEqual([])
  })

  it(`#EXP-2586 an agent outside the Assistant's scope, or another member's agent, hears where to answer`, async () => {
    const w = await world()
    // The Assistant's Teams pick leaves team A out (#FEED-397: an empty one = every team).
    const b = await team(w.me.id)
    invalidateMembershipCaches()
    await db.update(sessions).set({ scopeTeamIds: [b] }).where(eq(sessions.id, w.conv))
    const agentConv = (await sendSession({ userId: w.me.id, input: { agentId: w.teamAgent.id, text: `Hi.` } })).sessionId
    const out = await (await tools(w.me, agentConv))(`sessions_send`, { sessionId: w.conv, text: `Out of scope.` })
    expect(out.isError).toBe(true)
    expect(text(out)).toContain(AGENT_TO_ASSISTANT_MESSAGE)
    await db.update(sessions).set({ scopeTeamIds: null }).where(eq(sessions.id, w.conv))
    // My conversation with an agent my teammate owns.
    const [mates] = await db
      .insert(agents)
      .values({ teamId: w.a, name: `Mates`, instructions: ``, triggers: [], defaults: { deviceId: w.deviceId, cli: null, account: null, model: null }, ownerId: w.mate.id, role: `agent` })
      .returning()
    const matesConv = (await sendSession({ userId: w.me.id, input: { agentId: mates!.id, text: `Hi.` } })).sessionId
    const theirs = await (await tools(w.me, matesConv))(`sessions_send`, { sessionId: w.conv, text: `Not mine.` })
    expect(theirs.isError).toBe(true)
    expect(text(theirs)).toContain(AGENT_TO_ASSISTANT_MESSAGE)
  })

  it(`a teammate's chat never reaches my Assistant, nor does my chat reach theirs`, async () => {
    const w = await world()
    const mateChat = (
      await sendSession({ userId: w.mate.id, input: { teamId: w.a, deviceId: w.deviceId, text: `Mate's work.` } })
    ).sessionId
    const mateCall = await tools(w.mate, mateChat)
    const toMine = await mateCall(`sessions_send`, { sessionId: w.conv, text: `Peek.` })
    expect(toMine.isError).toBe(true)
    expect((await mateCall(`sessions`, { op: `get`, id: w.conv })).isError).toBe(true)
    const call = await tools(w.me, w.chat)
    expect((await call(`sessions_send`, { sessionId: w.mateConv, text: `Peek.` })).isError).toBe(true)
    // The host of the shared device (me) speaking for the teammate's chat
    // on it reaches nothing of my personal team through that chat.
    const hostCall = await tools(w.me, mateChat)
    expect((await hostCall(`sessions_send`, { sessionId: w.conv, text: `Via the host.` })).isError).toBe(true)
  })
})

// #FEED-385: a chat the member's own Assistant started is a plain chat: the
// device runs it on a key bound to the session (the brief names no agent),
// and on that key it may move files between the member's machines. A team
// agent's tree and the Assistant's conversation keep their agent keys and
// stay refused, and so does any request on a non-own credential.
describe.skipIf(!ready.ok)(`#FEED-385 transfers from a chat the Assistant started`, () => {
  const access = (u: McpUser, sessionId: string, ownCredential: boolean) =>
    confineMcpAccessToActingSession(
      FULL_ACCESS,
      new Request(`https://x.test/api/mcp`, { headers: { "x-exp-session-id": sessionId } }),
      u.id,
      sessionId,
      ownCredential
    )
  /** A transfer call as that request makes it (assertTransfersAllowed). */
  const transfer = async (u: McpUser, sessionId: string, ownCredential: boolean) => {
    const confined = await access(u, sessionId, ownCredential)
    return () => assertTransfersAllowed(confined)
  }

  it(`its brief names no agent and its own key may transfer, from it and from its children`, async () => {
    const w = await world()
    expect((await composeSessionBrief(w.chat)).rootAgentId).toBeNull()
    expect(await transfer(w.me, w.chat, true)).not.toThrow()
    const child = (
      await sendSession({ userId: w.me.id, callerSessionId: w.chat, viaMcp: true, input: { parentId: w.chat, text: `Child.` } })
    ).sessionId
    expect(await transfer(w.me, child, true)).not.toThrow()
    // A root the chat starts stays the Assistant's chat (its started_by_agent_id).
    const next = (
      await sendSession({ userId: w.me.id, callerSessionId: w.chat, viaMcp: true, input: { teamId: w.a, text: `Another.` } })
    ).sessionId
    expect((await composeSessionBrief(next)).rootAgentId).toBeNull()
    expect(await transfer(w.me, next, true)).not.toThrow()
    // Not on a team's agent key, whatever session it names.
    expect(await transfer(w.me, w.chat, false)).toThrow(/not granted access/)
  })

  it(`a team agent's tree and the Assistant's conversation stay refused`, async () => {
    const w = await world()
    const agentConv = (await sendSession({ userId: w.me.id, input: { agentId: w.teamAgent.id, text: `Hi.` } })).sessionId
    expect((await composeSessionBrief(agentConv)).rootAgentId).toBe(w.teamAgent.id)
    expect(await transfer(w.me, agentConv, true)).toThrow(/not granted access/)
    const agentRoot = (
      await sendSession({ userId: w.me.id, callerSessionId: agentConv, viaMcp: true, input: { teamId: w.a, text: `Work.` } })
    ).sessionId
    expect((await composeSessionBrief(agentRoot)).rootAgentId).toBe(w.teamAgent.id)
    expect(await transfer(w.me, agentRoot, true)).toThrow(/not granted access/)
    expect((await composeSessionBrief(w.conv)).rootAgentId).not.toBeNull()
    expect(await transfer(w.me, w.conv, true)).toThrow(/not granted access/)
  })
})

// #FEED-385 (independent read): the same chat on a member SPACE. Its session
// key is minted through the space (metadata `spaceId`), so the gate resolves
// it as the space's (lib/emcp/gate.ts: reach = personal + spaceTeams, origin
// `session`, `space` set). Three layers refuse its transfer: the space's tool
// allowlist (member-space.json `tools` has no transfers op), its access
// (`accessForActingSession` never counts a space key as the member's own
// credential, so no `ownChat`), and `devices.startTransfer`
// (`assertOutsideSpace`).
describe.skipIf(!ready.ok)(`#FEED-385 an Assistant-started chat on a member space`, () => {
  it(`may not transfer: the space's key is no own credential`, async () => {
    const w = await world()
    // The mate's server, opted into the member's Assistant for team A, and
    // the member's space on it (member-space.json: a devices row of theirs).
    const [host] = await db
      .insert(devices)
      .values({ userId: w.mate.id, deviceId: `host-${id8()}`, label: `box`, kind: `server`, sharedTeamIds: [w.a], assistantTeamIds: [w.a] })
      .returning({ id: devices.id })
    const spaceDeviceId = `space-${crypto.randomUUID()}`
    const [spaceRow] = await db
      .insert(devices)
      .values({ userId: w.me.id, deviceId: spaceDeviceId, label: `box`, kind: `server`, spaceHostId: host!.id, spaceTeamId: w.a })
      .returning({ id: devices.id })
    invalidateMembershipCaches()
    const space = await loadSpaceGrant(db, w.me.id, spaceRow!.id)
    expect(space?.reach).toEqual(expect.arrayContaining([w.personal, w.a]))
    await db.update(sessions).set({ deviceId: spaceDeviceId }).where(eq(sessions.id, w.chat))
    expect((await composeSessionBrief(w.chat)).rootAgentId).toBeNull()

    // What the gate resolves for a session key minted through the space
    // (no scope: the space's reach, origin `session`).
    const resolved = {
      access: await resolveMcpAccessForGrant({ allTeams: false, teamIds: space!.reach, boardIds: [] }, `session`),
      clientId: null,
      space: space!,
    }
    const request = new Request(`https://x.test/api/mcp`, { headers: { "x-exp-session-id": w.chat } })
    const access = await runInSpace(space!, () => accessForActingSession(resolved, request, w.me.id, w.chat))
    expect(access.ownChat).toBeUndefined()
    expect(() => assertTransfersAllowed(access)).toThrow(/not granted access/)

    // Through the tool, as the gate serves it (inside the space): not on the
    // space's allowlist.
    const handlers = new Map<string, (args: Record<string, unknown>, extra: unknown) => Promise<ToolResult>>()
    const server = {
      registerTool: (name: string, _def: unknown, handler: (args: Record<string, unknown>, extra: unknown) => Promise<ToolResult>) => {
        handlers.set(name, handler)
      },
    }
    registerNounTools(server as never, w.me, request, access, w.chat)
    const sent = await runInSpace(space!, async () => {
      try {
        return await handlers.get(`exponential_transfers_write`)!(
          { op: `send`, fromDeviceId: w.deviceId, toDeviceId: spaceDeviceId, srcPath: `~/a`, destPath: `~/b` },
          {}
        )
      } catch (e) {
        return { isError: true, content: [{ type: `text`, text: e instanceof Error ? e.message : String(e) }] }
      }
    })
    expect(sent.isError).toBe(true)
    expect(text(sent)).toBe(SPACE_TOOL_MESSAGE)

    // And the procedure underneath refuses anything speaking through a space.
    const devicesCaller = devicesRouter.createCaller({
      session: { user: { id: w.me.id }, session: { id: `s` } },
      db,
      request: new Request(`http://x.test`),
    } as never)
    await expect(
      runInSpace(space!, () => devicesCaller.startTransfer({ fromDeviceId: w.deviceId, toDeviceId: spaceDeviceId, srcPath: `~/a`, destPath: `~/b` }))
    ).rejects.toThrow(SPACE_KEY_MESSAGE)

    // The same chat on the member's own session key (no space) may.
    const own = await accessForActingSession({ access: FULL_ACCESS, clientId: null }, request, w.me.id, w.chat)
    expect(own.ownChat).toBe(true)
  })
})
