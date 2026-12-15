// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, boards, devices, issues, messages, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-1720 (packages/eagent/fixtures/tree.json `treeTeams`, emcp
// access.json `assistantScope`): the member's Assistant in their hidden
// personal team works across their teams. #EXP-2027 (`treeScope`): a plain
// chat works in its team + its Teams pick; every session's MCP is clamped. Against the REAL migrated Postgres.

process.env.BETTER_AUTH_SECRET ||= `assistant-scope-test-secret-0123456789abcdef`

vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
  notifySessionAsk: async () => {},
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))

const ready = await probeRealDb(
  `SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'sessions' AND column_name = 'scope_team_ids') AS ok`
)
if (!ready.ok) console.info(`[assistant-scope.real-db] skipped: ${ready.reason}`)

const { sendSession, SCOPE_NOT_PICKABLE_MESSAGE, TEAM_OUT_OF_SCOPE_MESSAGE, AGENT_TEAM_ONLY_MESSAGE } = await import(
  `@/lib/sessions/send`
)
const { endSession } = await import(`@/lib/sessions/lifecycle`)
const { treeTeams } = await import(`@/lib/sessions/tree-teams`)
const { confineMcpAccessToActingSession } = await import(`@/lib/sessions/acting`)
const { FULL_ACCESS } = await import(`@/lib/emcp/scope`)
const { watchSessions } = await import(`@/lib/sessions/bus`)
const { getMemberTeamIds, getTeamMember, getUserTeamIds } = await import(`@/lib/auth/membership`)
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function user(): Promise<string> {
  const id = `scope-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@scope.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function team(owner: string, kind: `team` | `personal` = `team`): Promise<string> {
  const [row] = await db
    .insert(teams)
    .values({ name: kind === `personal` ? `Personal` : `Team`, slug: `scope-${id8()}`, kind, ownerId: kind === `personal` ? owner : null })
    .returning({ id: teams.id })
  made.teams.push(row!.id)
  if (kind === `team`) await db.insert(teamMembers).values({ teamId: row!.id, userId: owner, role: `owner` })
  return row!.id
}

async function world() {
  const me = await user()
  const a = await team(me)
  const b = await team(me)
  const other = await user()
  const foreign = await team(other)
  const personal = await team(me, `personal`)
  invalidateMembershipCaches()
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: me, deviceId, label: `mac`, kind: `desktop` })
  const [assistant] = await db
    .insert(agents)
    .values({ teamId: personal, name: `Assistant`, instructions: ``, triggers: [], defaults: { deviceId: deviceId, cli: null, account: null, model: null }, ownerId: me, role: `assistant` })
    .returning()
  const [teamAgent] = await db
    .insert(agents)
    .values({ teamId: a, name: `Sloppy`, instructions: ``, triggers: [], defaults: { deviceId: deviceId, cli: null, account: null, model: null }, ownerId: me, role: `agent` })
    .returning()
  const conv = await sendSession({ userId: me, input: { agentId: assistant!.id, text: `Hi.` } })
  return { me, a, b, foreign, personal, deviceId, assistant: assistant!, teamAgent: teamAgent!, conv: conv.sessionId }
}

describe.skipIf(!ready.ok)(`#EXP-1720 the Assistant's teams`, () => {
  it(`the personal team: synced and counted as membership, never a joined team`, async () => {
    const w = await world()
    expect(await getUserTeamIds(w.me)).toEqual(expect.arrayContaining([w.a, w.b, w.personal]))
    expect(await getMemberTeamIds(w.me)).toEqual(expect.arrayContaining([w.a, w.b]))
    expect(await getMemberTeamIds(w.me)).not.toContain(w.personal)
    expect((await getTeamMember(w.me, w.personal))?.role).toBe(`member`)
    expect(await getTeamMember(`nobody`, w.personal)).toBeUndefined()
  })

  it(`a desktop shared with one team still runs its owner's Assistant`, async () => {
    const w = await world()
    const shared = `dev-${id8()}`
    await db.insert(devices).values({ userId: w.me, deviceId: shared, label: `box`, kind: `desktop`, sharedTeamIds: [w.a] })
    await db.update(agents).set({ defaults: sql`${agents.defaults} || jsonb_build_object('deviceId', ${shared}::text)` }).where(eq(agents.id, w.assistant.id))
    await db.delete(sessions).where(eq(sessions.id, w.conv))
    const conv = await sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `Hi.` } })
    const [root] = await db.select().from(sessions).where(eq(sessions.id, conv.sessionId))
    expect(root).toMatchObject({ teamId: w.personal, deviceId: shared })
  })

  it(`its conversation lives in the personal team; nothing picked = every team of the member`, async () => {
    const w = await world()
    const [root] = await db.select().from(sessions).where(eq(sessions.id, w.conv))
    expect(root!.teamId).toBe(w.personal)
    expect((await treeTeams(w.conv)).sort()).toEqual([w.personal, w.a, w.b].sort())
  })

  it(`a turn's Teams pick becomes the root's scope, ∩ the member's teams`, async () => {
    const w = await world()
    const sent = await sendSession({
      userId: w.me,
      input: { agentId: w.assistant.id, text: `Only B.`, scopeTeamIds: [w.b, w.foreign, w.personal, w.b] },
    })
    const [root] = await db.select({ scope: sessions.scopeTeamIds }).from(sessions).where(eq(sessions.id, w.conv))
    expect(root!.scope).toEqual([w.b])
    const [message] = await db.select({ scope: messages.scopeTeamIds }).from(messages).where(eq(messages.id, sent.messageId!))
    expect(message!.scope).toEqual([w.b])
    expect(await treeTeams(w.conv)).toEqual([w.personal, w.b])
    await sendSession({ userId: w.me, input: { sessionId: w.conv, text: `All again.`, scopeTeamIds: null } })
    expect((await treeTeams(w.conv)).sort()).toEqual([w.personal, w.a, w.b].sort())
  })

  it(`#FEED-397: a turn with no Teams pick works in every team, a stored pick is cleared`, async () => {
    const w = await world()
    await sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `B only.`, scopeTeamIds: [w.b] } })
    expect(await treeTeams(w.conv)).toEqual([w.personal, w.b])
    // A session's message (a child's report) is no turn of the member's: the pick stays.
    const child = await sendSession({ userId: w.me, callerSessionId: w.conv, viaMcp: true, input: { parentId: w.conv, teamId: w.b, text: `Go.` } })
    await sendSession({ userId: w.me, callerSessionId: child.sessionId, viaMcp: true, input: { sessionId: w.conv, text: `Done.` } })
    expect(await treeTeams(w.conv)).toEqual([w.personal, w.b])
    for (const input of [{ sessionId: w.conv, text: `No pick.` }, { agentId: w.assistant.id, text: `No pick either.` }]) {
      await db.update(sessions).set({ scopeTeamIds: [w.b] }).where(eq(sessions.id, w.conv))
      await sendSession({ userId: w.me, input })
      const [root] = await db.select({ scope: sessions.scopeTeamIds }).from(sessions).where(eq(sessions.id, w.conv))
      expect(root!.scope).toBeNull()
      expect((await treeTeams(w.conv)).sort()).toEqual([w.personal, w.a, w.b].sort())
    }
  })

  it(`#FEED-397: a pick that leaves no team (empty, the personal team alone) = every team, never the personal team only`, async () => {
    const w = await world()
    await sendSession({ userId: w.me, input: { sessionId: w.conv, text: `Only this team.`, scopeTeamIds: [w.personal] } })
    const [root] = await db.select({ scope: sessions.scopeTeamIds }).from(sessions).where(eq(sessions.id, w.conv))
    expect(root!.scope).toBeNull()
    expect((await treeTeams(w.conv)).sort()).toEqual([w.personal, w.a, w.b].sort())
    // A root an older server stored `[]` on reaches every team too.
    await db.update(sessions).set({ scopeTeamIds: [] }).where(eq(sessions.id, w.conv))
    expect((await treeTeams(w.conv)).sort()).toEqual([w.personal, w.a, w.b].sort())
    const access = await confineMcpAccessToActingSession(FULL_ACCESS, new Request(`http://test/api/mcp`), w.me, w.conv)
    expect([...access.visibleTeamIds].sort()).toEqual([w.personal, w.a, w.b].sort())
  })

  it(`#FEED-313: a chat the Assistant starts in another team reports back into its conversation`, async () => {
    const w = await world()
    const as = { userId: w.me, callerSessionId: w.conv, viaMcp: true }
    const started = await sendSession({ ...as, input: { teamId: w.a, deviceId: w.deviceId, text: `Read a window title.` } })
    const inConv = async () => db.select().from(messages).where(eq(messages.sessionId, w.conv))
    expect((await inConv()).map((m) => m.card)).toContainEqual({ kind: `thread_started`, sessionId: started.sessionId })
    await endSession({ userId: w.me, sessionId: started.sessionId, summary: `The screen is locked.` })
    expect((await inConv()).filter((m) => m.authorSessionId === started.sessionId)).toMatchObject([
      { body: `The screen is locked.`, card: { kind: `report`, sessionId: started.sessionId, final: true }, consumedAt: null },
    ])
  })

  it(`#FEED-313: from a conversation others read, nothing crosses teams`, async () => {
    const w = await world()
    const as = { userId: w.me, callerSessionId: w.conv, viaMcp: true }
    await db.update(sessions).set({ shared: true }).where(eq(sessions.id, w.conv))
    const started = await sendSession({ ...as, input: { teamId: w.a, deviceId: w.deviceId, text: `Read a window title.` } })
    await endSession({ userId: w.me, sessionId: started.sessionId, summary: `Mine.` })
    const rows = await db.select().from(messages).where(eq(messages.sessionId, w.conv))
    expect(rows.filter((m) => m.authorSessionId === started.sessionId)).toEqual([])
  })

  it(`#EXP-1714: a message to the Assistant naming any team of the member lands in its conversation`, async () => {
    const w = await world()
    const sent = await sendSession({ userId: w.me, input: { teamId: w.a, agentId: w.assistant.id, text: `From A.` } })
    expect(sent.sessionId).toBe(w.conv)
  })

  it(`#EXP-2027: a Teams pick into a child or a team agent's tree is refused`, async () => {
    const w = await world()
    const chat = await sendSession({ userId: w.me, input: { teamId: w.a, deviceId: w.deviceId, text: `Work.` } })
    const as = { userId: w.me, callerSessionId: chat.sessionId, viaMcp: true }
    const child = await sendSession({ ...as, input: { parentId: chat.sessionId, text: `Help.` } })
    await expect(
      sendSession({ userId: w.me, input: { sessionId: child.sessionId, text: `Hi.`, scopeTeamIds: [w.b] } })
    ).rejects.toThrow(SCOPE_NOT_PICKABLE_MESSAGE)
    await expect(
      sendSession({ userId: w.me, input: { agentId: w.teamAgent.id, text: `Hi.`, scopeTeamIds: [w.a] } })
    ).rejects.toThrow(SCOPE_NOT_PICKABLE_MESSAGE)
  })

  it(`#EXP-2027: a plain chat's Teams pick becomes its scope; null = its own team only`, async () => {
    const w = await world()
    const chat = await sendSession({ userId: w.me, input: { teamId: w.a, deviceId: w.deviceId, text: `Work.` } })
    expect(await treeTeams(chat.sessionId)).toEqual([w.a])
    await sendSession({
      userId: w.me,
      input: { sessionId: chat.sessionId, text: `B too.`, scopeTeamIds: [w.b, w.foreign, w.a, w.b] },
    })
    const [root] = await db.select({ scope: sessions.scopeTeamIds }).from(sessions).where(eq(sessions.id, chat.sessionId))
    expect(root!.scope).toEqual([w.b])
    expect(await treeTeams(chat.sessionId)).toEqual([w.a, w.b])
    await sendSession({ userId: w.me, input: { sessionId: chat.sessionId, text: `A only.`, scopeTeamIds: null } })
    expect(await treeTeams(chat.sessionId)).toEqual([w.a])
  })

  it(`#EXP-2027: a new plain chat starts with its Teams pick; its children start in any of its teams`, async () => {
    const w = await world()
    const chat = await sendSession({
      userId: w.me,
      input: { teamId: w.a, deviceId: w.deviceId, text: `Both boards.`, scopeTeamIds: [w.b, w.foreign] },
    })
    const [root] = await db.select().from(sessions).where(eq(sessions.id, chat.sessionId))
    expect(root).toMatchObject({ teamId: w.a, scopeTeamIds: [w.b], startedByAgentId: null })
    const as = { userId: w.me, callerSessionId: chat.sessionId, viaMcp: true }
    const child = await sendSession({ ...as, input: { parentId: chat.sessionId, teamId: w.b, text: `Read B.` } })
    const [row] = await db.select().from(sessions).where(eq(sessions.id, child.sessionId))
    expect(row).toMatchObject({ teamId: w.b, rootId: chat.sessionId })
    await expect(sendSession({ ...as, input: { teamId: w.foreign, text: `Not mine.` } })).rejects.toThrow(
      TEAM_OUT_OF_SCOPE_MESSAGE
    )
  })

  it(`#EXP-2027: a plain chat's session neither starts nor picks outside its teams`, async () => {
    const w = await world()
    const chat = await sendSession({ userId: w.me, input: { teamId: w.a, deviceId: w.deviceId, text: `Work.` } })
    const as = { userId: w.me, callerSessionId: chat.sessionId, viaMcp: true }
    await expect(sendSession({ ...as, input: { teamId: w.b, deviceId: w.deviceId, text: `B.` } })).rejects.toThrow(
      TEAM_OUT_OF_SCOPE_MESSAGE
    )
    await expect(
      sendSession({ ...as, input: { sessionId: chat.sessionId, text: `Widen.`, scopeTeamIds: [w.b] } })
    ).rejects.toThrow(TEAM_OUT_OF_SCOPE_MESSAGE)
  })

  it(`#EXP-2027: the gate clamps every session's request to its tree's teams`, async () => {
    const w = await world()
    const chat = await sendSession({ userId: w.me, input: { teamId: w.a, deviceId: w.deviceId, text: `Work.` } })
    const clamp = (sessionId: string | null) =>
      confineMcpAccessToActingSession(FULL_ACCESS, new Request(`http://test/api/mcp`), w.me, sessionId)
    expect((await clamp(null)).full).toBe(true)
    const own = await clamp(chat.sessionId)
    expect(own).toMatchObject({ full: false, origin: `session` })
    expect([...own.visibleTeamIds]).toEqual([w.a])
    await sendSession({ userId: w.me, input: { sessionId: chat.sessionId, text: `B too.`, scopeTeamIds: [w.b] } })
    expect([...(await clamp(chat.sessionId)).visibleTeamIds].sort()).toEqual([w.a, w.b].sort())
    const agentConv = await sendSession({ userId: w.me, input: { agentId: w.teamAgent.id, text: `Hi.` } })
    const agent = await clamp(agentConv.sessionId)
    expect(agent).toMatchObject({ full: false, origin: `agent` })
    expect([...agent.visibleTeamIds]).toEqual([w.a])
  })

  it(`its children and chats start in a team of its scope, never outside it`, async () => {
    const w = await world()
    await sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `B only.`, scopeTeamIds: [w.b] } })
    const as = { userId: w.me, callerSessionId: w.conv, viaMcp: true }
    const child = await sendSession({ ...as, input: { parentId: w.conv, teamId: w.b, text: `Fix it in B.` } })
    const [row] = await db.select().from(sessions).where(eq(sessions.id, child.sessionId))
    expect(row).toMatchObject({ teamId: w.b, rootId: w.conv, parentId: w.conv })
    const chat = await sendSession({ ...as, input: { teamId: w.b, text: `A chat in B.` } })
    const [chatRow] = await db.select().from(sessions).where(eq(sessions.id, chat.sessionId))
    expect(chatRow).toMatchObject({ teamId: w.b, deviceId: w.deviceId, startedByAgentId: w.assistant.id })
    await expect(sendSession({ ...as, input: { parentId: w.conv, teamId: w.a, text: `A is out.` } })).rejects.toThrow(
      TEAM_OUT_OF_SCOPE_MESSAGE
    )
    await expect(sendSession({ ...as, input: { teamId: w.foreign, text: `Not mine.` } })).rejects.toThrow(
      TEAM_OUT_OF_SCOPE_MESSAGE
    )
  })

  it(`a team agent's tree stays in its team`, async () => {
    const w = await world()
    const conv = await sendSession({ userId: w.me, input: { agentId: w.teamAgent.id, text: `Hi.` } })
    await expect(
      sendSession({
        userId: w.me,
        callerSessionId: conv.sessionId,
        viaMcp: true,
        input: { parentId: conv.sessionId, teamId: w.b, text: `Elsewhere.` },
      })
    ).rejects.toThrow(AGENT_TEAM_ONLY_MESSAGE)
  })

  it(`it watches sessions of its scope teams only`, async () => {
    const w = await world()
    await sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `B only.`, scopeTeamIds: [w.b] } })
    const inB = await sendSession({ userId: w.me, input: { teamId: w.b, deviceId: w.deviceId, text: `B work.` } })
    const inA = await sendSession({ userId: w.me, input: { teamId: w.a, deviceId: w.deviceId, text: `A work.` } })
    const watched = await db.transaction((tx) => watchSessions(tx, w.conv, [inB.sessionId, inA.sessionId]))
    expect(watched).toEqual([inB.sessionId])
  })
})

// #EXP-2082 (agent-settings.json `assistant.chatTeams` (1), (5)): a message
// names the issues of its TREE's teams (`#IDENT` refs, an issue forwarded to
// a conversation, which is what `sessions.linkIssues` does for one).
async function issueIn(teamId: string, creatorId: string): Promise<string> {
  const [board] = await db.insert(boards).values({ teamId, name: `Exp`, slug: `exp-${id8()}`, prefix: `EXP` }).returning()
  const [issue] = await db
    .insert(issues)
    .values({ boardId: board!.id, teamId, title: `An issue`, description: `Read me.`, creatorId })
    .returning()
  return issue!.id
}

describe.skipIf(!ready.ok)(`#EXP-2082 the issues a message may name are the tree's teams'`, () => {
  const REFUSED = `Every issue must belong to the session's team`

  it(`the Assistant's conversation takes a ref and a link in each of the member's teams, never a foreign team's`, async () => {
    const w = await world()
    const [inA, inB, inForeign] = [await issueIn(w.a, w.me), await issueIn(w.b, w.me), await issueIn(w.foreign, w.me)]
    for (const issueId of [inA, inB]) {
      const ref = await sendSession({ userId: w.me, input: { sessionId: w.conv, text: `See it.`, refIssueIds: [issueId] } })
      const [row] = await db.select({ refs: messages.refIssueIds }).from(messages).where(eq(messages.id, ref.messageId!))
      expect(row!.refs).toEqual([issueId])
      // What `sessions.linkIssues` sends for a conversation (it links nothing).
      const link = await sendSession({ userId: w.me, input: { sessionId: w.conv, issueIds: [issueId] } })
      const [brief] = await db.select({ brief: messages.issueBrief }).from(messages).where(eq(messages.id, link.messageId!))
      expect(brief!.brief).toContain(`An issue`)
    }
    await expect(
      sendSession({ userId: w.me, input: { sessionId: w.conv, text: `Theirs.`, refIssueIds: [inForeign] } })
    ).rejects.toThrow(REFUSED)
    await expect(sendSession({ userId: w.me, input: { sessionId: w.conv, issueIds: [inForeign] } })).rejects.toThrow(REFUSED)
    // The first message to the Assistant (no conversation yet) reads them too.
    await db.delete(sessions).where(eq(sessions.id, w.conv))
    const first = await sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `Start.`, issueIds: [inB], refIssueIds: [inA] } })
    expect(first.messageId).toBeTruthy()
    await db.delete(sessions).where(eq(sessions.id, first.sessionId))
    await expect(
      sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `Start.`, issueIds: [inForeign] } })
    ).rejects.toThrow(REFUSED)
  })

  it(`with a pick of B only it refuses A's; the pick a call carries is the one its refs are checked against`, async () => {
    const w = await world()
    const [inA, inB] = [await issueIn(w.a, w.me), await issueIn(w.b, w.me)]
    // The same call narrows to B and names A: refused, and nothing stored.
    await expect(
      sendSession({ userId: w.me, input: { sessionId: w.conv, text: `A.`, refIssueIds: [inA], scopeTeamIds: [w.b] } })
    ).rejects.toThrow(REFUSED)
    await expect(
      sendSession({ userId: w.me, input: { sessionId: w.conv, issueIds: [inA], scopeTeamIds: [w.b] } })
    ).rejects.toThrow(REFUSED)
    const [kept] = await db.select({ scope: sessions.scopeTeamIds }).from(sessions).where(eq(sessions.id, w.conv))
    expect(kept!.scope).toBeNull()
    await sendSession({ userId: w.me, input: { sessionId: w.conv, text: `B.`, refIssueIds: [inB], scopeTeamIds: [w.b] } })
    // The same call widens again and names A: taken.
    const widened = await sendSession({
      userId: w.me,
      input: { sessionId: w.conv, text: `A again.`, refIssueIds: [inA], scopeTeamIds: null },
    })
    expect(widened.messageId).toBeTruthy()
    // #FEED-397: a turn with no pick works in every team, so it names A too.
    await sendSession({ userId: w.me, input: { sessionId: w.conv, text: `B.`, refIssueIds: [inB], scopeTeamIds: [w.b] } })
    const unpicked = await sendSession({ userId: w.me, input: { sessionId: w.conv, text: `A.`, refIssueIds: [inA] } })
    expect(unpicked.messageId).toBeTruthy()
  })

  it(`a team agent's tree and a pick-less plain chat still refuse another team's; a picked team's ref is taken (#EXP-2027)`, async () => {
    const w = await world()
    const [inA, inB] = [await issueIn(w.a, w.me), await issueIn(w.b, w.me)]
    const agentConv = await sendSession({ userId: w.me, input: { agentId: w.teamAgent.id, text: `Hi.`, refIssueIds: [inA] } })
    await expect(
      sendSession({ userId: w.me, input: { sessionId: agentConv.sessionId, text: `B.`, refIssueIds: [inB] } })
    ).rejects.toThrow(REFUSED)
    await expect(sendSession({ userId: w.me, input: { sessionId: agentConv.sessionId, issueIds: [inB] } })).rejects.toThrow(REFUSED)
    const chat = await sendSession({ userId: w.me, input: { teamId: w.a, deviceId: w.deviceId, text: `Work.`, refIssueIds: [inA] } })
    await expect(
      sendSession({ userId: w.me, input: { sessionId: chat.sessionId, text: `B.`, refIssueIds: [inB] } })
    ).rejects.toThrow(REFUSED)
    // A LINK on a worker stays its own team's (the lifecycle is one team's).
    await expect(sendSession({ userId: w.me, input: { sessionId: chat.sessionId, issueIds: [inB] } })).rejects.toThrow(REFUSED)
    const picked = await sendSession({
      userId: w.me,
      input: { sessionId: chat.sessionId, text: `B too.`, refIssueIds: [inB], scopeTeamIds: [w.b] },
    })
    expect(picked.messageId).toBeTruthy()
    await expect(sendSession({ userId: w.me, input: { sessionId: chat.sessionId, issueIds: [inB] } })).rejects.toThrow(REFUSED)
  })
})
