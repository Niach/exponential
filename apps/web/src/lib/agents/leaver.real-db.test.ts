// @vitest-environment node
// Leaving a team (lib/agents/leaver.ts): what ran there in the leaver's name
// ends or pauses, everything else goes on.
import { afterAll, describe, expect, it, vi } from "vitest"
import { asc, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, apps, devices, messages, notifications, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => null,
}))
process.env.AGENT_GROUP_CHATS = `on`

const ready = await probeRealDb(`SELECT to_regclass('agents') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[leaver.real-db] skipped: ${ready.reason}`)

const { teamMembersRouter } = await import(`@/lib/trpc/team-members`)
const { agentsRouter } = await import(`@/lib/trpc/agents`)
const { sendSession } = await import(`@/lib/sessions/send`)
const { loadSessionForUser } = await import(`@/lib/sessions/access`)
const { inSession } = await import(`@/lib/sessions/messages`)
const { fireScheduledTriggers } = await import(`@/lib/agents/triggers`)
const { emitEventInTx } = await import(`@/lib/events`)
const { endOrphanedSessions, pauseOwnerlessAgents } = await import(`@/lib/agents/leaver`)
const { guardAndCleanupTeamsForUserDeletion } = await import(`@/lib/account-deletion`)
const { SANDBOXED_CHAT_OVER } = await import(`@/lib/sessions/sandbox`)
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  delete process.env.AGENT_GROUP_CHATS
  if (!ready.ok) return
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  for (const id of made.users) await db.execute(sql`DELETE FROM users WHERE id = ${id}`)
})

async function user(name: string): Promise<string> {
  const id = `leaver-${id8()}`
  await db.execute(sql`INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at) VALUES (${id}, ${name}, ${`${id}@leaver.test`}, true, false, now(), now())`)
  made.users.push(id)
  return id
}
async function team(...members: Array<[string, `owner` | `member`]>): Promise<string> {
  const [row] = await db.insert(teams).values({ name: `Leaver`, slug: `leaver-${id8()}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values(members.map(([userId, role]) => ({ teamId: row!.id, userId, role })))
  invalidateMembershipCaches()
  return row!.id
}
async function box(userId: string, sharedTeamIds: string[]): Promise<string> {
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId, deviceId, label: `box`, kind: `server`, lastSeenAt: new Date(), sharedTeamIds })
  return deviceId
}
const TRIGGERS = [
  { id: crypto.randomUUID(), kind: `schedule`, cron: `* * * * *`, tz: `UTC`, enabled: true },
  { id: crypto.randomUUID(), kind: `event`, name: `ui-changed`, enabled: true },
]
const agent = async (teamId: string, ownerId: string, deviceId: string) =>
  (await db.insert(agents).values({ teamId, ownerId, name: `Triage`, triggers: TRIGGERS, defaults: { deviceId, cli: null, account: null, model: null } } as never).returning())[0]!
const agentRow = async (id: string) => (await db.select().from(agents).where(eq(agents.id, id)))[0]!
const row = async (id: string) => (await db.select().from(sessions).where(eq(sessions.id, id)))[0]!
const lines = async (id: string) => (await db.select().from(messages).where(inSession(id)).orderBy(asc(messages.createdAt))).map((line) => line.body)
const on = async (id: string) => (await agentRow(id)).triggers.map((trigger) => trigger.enabled !== false)
const ctx = (userId: string) => ({ session: { user: { id: userId }, session: { id: `s` } }, db, request: new Request(`http://x.test`) }) as never
const remove = async (by: string, userId: string, teamId: string) => {
  const [member] = await db.select().from(teamMembers).where(sql`${teamMembers.userId} = ${userId} AND ${teamMembers.teamId} = ${teamId}`)
  return teamMembersRouter.createCaller(ctx(by)).remove({ memberId: member!.id })
}
const deleteAccount = (userId: string) =>
  db.transaction(async (tx) => {
    await guardAndCleanupTeamsForUserDeletion(tx, userId, `self`)
    await tx.execute(sql`DELETE FROM users WHERE id = ${userId}`)
  })
const told = async (userId: string) => (await db.select().from(notifications).where(eq(notifications.userId, userId))).map((n) => [n.title, n.body])

async function world() {
  const [owner, leaver] = [await user(`Olga`), await user(`Lee`)]
  const [here, there] = [await team([owner, `owner`], [leaver, `member`]), await team([owner, `owner`], [leaver, `member`])]
  const [shared, own] = [await box(owner, [here, there]), await box(leaver, [])]
  return { owner, leaver, here, there, shared, own }
}
const chat = async (userId: string, teamId: string, deviceId: string) => (await sendSession({ userId, input: { teamId, deviceId, text: `hi` } as never })).sessionId

describe.skipIf(!ready.ok)(`leaving a team`, () => {
  for (const how of [`left`, `was removed`] as const) {
    it(`ends the sessions of who ${how}, and only those`, async () => {
      const w = await world()
      const mine = await chat(w.leaver, w.here, w.shared)
      const onOwn = await chat(w.leaver, w.here, w.own)
      const mates = await chat(w.owner, w.here, w.shared)
      const elsewhere = await chat(w.leaver, w.there, w.shared)
      await db.update(sessions).set({ status: `running`, busy: true, branch: `exp/x` }).where(eq(sessions.id, mine))
      await remove(how === `left` ? w.leaver : w.owner, w.leaver, w.here)
      expect(await row(mine)).toMatchObject({ status: `ended`, endReason: `stopped`, busy: false, branch: `exp/x` })
      expect((await row(onOwn)).status).toBe(`ended`)
      expect((await lines(mine)).filter((line) => line === `Ended because Lee ${how === `left` ? `left` : `is no longer in`} the team. Work saved on its branch is still there.`)).toHaveLength(1)
      // Readable for who could read it, no longer for the leaver.
      expect((await loadSessionForUser(w.owner, mine)).id).toBe(mine)
      await expect(loadSessionForUser(w.leaver, mine)).rejects.toBeTruthy()
      for (const id of [mates, elsewhere]) expect((await row(id)).status).not.toBe(`ended`)
    })
  }

  it(`pauses their agents there, tells the owners once, and nothing fires`, async () => {
    const w = await world()
    const theirs = await agent(w.here, w.leaver, w.shared)
    const other = await agent(w.here, w.owner, w.shared)
    const elsewhere = await agent(w.there, w.leaver, w.shared)
    const talk = (await sendSession({ userId: w.owner, input: { agentId: theirs.id, text: `hello` } })).sessionId
    expect((await row(talk)).userId).toBe(w.leaver)
    await remove(w.leaver, w.leaver, w.here)
    expect([await on(theirs.id), await on(other.id), await on(elsewhere.id)]).toEqual([[false, false], [true, true], [true, true]])
    // The group chat ran in their name: ended, readable, and off the agent.
    expect(await row(talk)).toMatchObject({ status: `ended`, agentId: null })
    expect((await loadSessionForUser(w.owner, talk)).id).toBe(talk)
    expect((await agentRow(theirs.id)).groupChatId).toBeNull()
    expect(await told(w.owner)).toEqual([[`Triage is paused because Lee left the team`, `Switch its triggers on in Settings > Agents to take it over.`]])
    expect(await told(w.leaver)).toEqual([])
    expect(await pauseOwnerlessAgents({ ownerIds: [w.leaver] })).toBe(0)
    // Who writes to it next starts its new chat, in their own name.
    const next = (await sendSession({ userId: w.owner, input: { agentId: theirs.id, text: `again` } })).sessionId
    expect(next).not.toBe(talk)
    expect((await row(next)).userId).toBe(w.owner)
  })

  it(`an owner takes the agent over by switching a trigger on, nobody else does`, async () => {
    const w = await world()
    const mate = await user(`Mia`)
    await db.insert(teamMembers).values({ teamId: w.here, userId: mate, role: `member` })
    invalidateMembershipCaches()
    const theirs = await agent(w.here, w.leaver, w.shared)
    const other = await agent(w.here, mate, w.shared)
    await remove(w.owner, w.leaver, w.here)
    const back = [{ ...TRIGGERS[0]!, enabled: true }, { ...TRIGGERS[1]!, enabled: false }]
    // One more trigger, switched on, is a takeover too.
    const second = await agent(w.here, w.leaver, w.shared)
    await agentsRouter.createCaller(ctx(w.owner)).update({ id: second.id, triggers: [{ ...TRIGGERS[0]!, enabled: false }, { ...TRIGGERS[1]!, id: crypto.randomUUID() }] } as never)
    expect((await agentRow(second.id)).ownerId).toBe(w.owner)
    for (const by of [mate, w.leaver]) await expect(agentsRouter.createCaller(ctx(by)).update({ id: theirs.id, triggers: back } as never)).rejects.toMatchObject({ code: expect.stringMatching(/FORBIDDEN|NOT_FOUND/) })
    // Another edit is no takeover.
    const as = agentsRouter.createCaller(ctx(w.owner))
    await as.update({ id: theirs.id, name: `Triage 2` } as never)
    expect((await agentRow(theirs.id)).ownerId).toBe(w.leaver)
    await as.update({ id: theirs.id, triggers: back } as never)
    expect((await agentRow(theirs.id)).ownerId).toBe(w.owner)
    expect(await on(theirs.id)).toEqual([true, false])
    // An agent whose owner is there keeps them.
    await as.update({ id: other.id, triggers: [{ ...TRIGGERS[0]!, enabled: false }, TRIGGERS[1]] } as never)
    await as.update({ id: other.id, triggers: TRIGGERS } as never)
    expect((await agentRow(other.id)).ownerId).toBe(mate)
  })

  it(`an agent left behind before fires nothing and is paused by the next pass`, async () => {
    const w = await world()
    const theirs = await agent(w.here, w.leaver, w.shared)
    await db.delete(teamMembers).where(sql`${teamMembers.userId} = ${w.leaver} AND ${teamMembers.teamId} = ${w.here}`)
    invalidateMembershipCaches()
    const at = Date.now()
    for (const minute of [0, 2, 4]) expect(await fireScheduledTriggers(new Date(at + minute * 60_000), [w.leaver])).toBe(0)
    await db.transaction((tx) => emitEventInTx(tx, { teamId: w.here, name: `ui-changed`, payload: {}, emittedBy: { server: true } }))
    expect(await db.select().from(sessions).where(eq(sessions.agentId, theirs.id))).toEqual([])
    expect(await pauseOwnerlessAgents({ ownerIds: [w.leaver] })).toBe(1)
    expect(await on(theirs.id)).toEqual([false, false])
    expect(await told(w.owner)).toHaveLength(1)
  })

  it(`who writes on in an ended chat of theirs becomes its starter`, async () => {
    const w = await world()
    const mine = await chat(w.leaver, w.here, w.shared)
    const mates = await chat(w.owner, w.here, w.shared)
    await remove(w.owner, w.leaver, w.here)
    expect((await sendSession({ userId: w.owner, input: { sessionId: mine, text: `go on` } })).sessionId).toBe(mine)
    expect(await row(mine)).toMatchObject({ status: `idle`, userId: w.owner, agentId: null, appId: null })
    expect(await endOrphanedSessions({ userIds: [w.leaver] })).toBe(0)
    // A member's own chat keeps its starter whoever writes.
    const mate = await user(`Mia`)
    await db.insert(teamMembers).values({ teamId: w.here, userId: mate, role: `member` })
    invalidateMembershipCaches()
    await db.update(sessions).set({ status: `ended`, endedAt: new Date() }).where(eq(sessions.id, mates))
    await sendSession({ userId: mate, input: { sessionId: mates, text: `go on` } })
    expect(await row(mates)).toMatchObject({ status: `idle`, userId: w.owner })
  })

  it(`that chat keeps its lines when the leaver's account goes`, async () => {
    const w = await world()
    const mine = await chat(w.leaver, w.here, w.shared)
    await remove(w.owner, w.leaver, w.here)
    await sendSession({ userId: w.owner, input: { sessionId: mine, text: `go on` } })
    expect(await row(mine)).toMatchObject({ userId: w.owner })
    const before = (await lines(mine)).length
    const owners = await db.select({ ownerId: messages.ownerId }).from(messages).where(inSession(mine))
    expect(new Set(owners.map((line) => line.ownerId))).toEqual(new Set([w.owner]))
    await db.execute(sql`DELETE FROM users WHERE id = ${w.leaver}`)
    expect(await lines(mine)).toHaveLength(before)
  })

  for (const [how, boxedRoot] of [[`left`, true], [`left`, false], [`deleted the account`, true], [`deleted the account`, false]] as const) {
    it(`what ran in the sandbox${boxedRoot ? `` : ` under a chat outside it`} for who ${how} is over, on every device and for everybody`, async () => {
      const w = await world()
      const mate = await user(`Mia`)
      await db.insert(teamMembers).values({ teamId: w.here, userId: mate, role: `member` })
      const [mates, owners] = [await box(mate, [w.here]), await box(w.owner, [w.here])]
      await db.update(devices).set({ sandbox: true, platform: `macos` }).where(eq(devices.deviceId, w.shared))
      for (const deviceId of [w.shared, mates, owners]) {
        await db.update(devices).set({ version: `0.14.223`, agentAccounts: { claude: { signedIn: true, email: `a@leaver.test`, profiles: [{ id: `p-${deviceId}`, signedIn: true, email: `a@leaver.test`, active: true }] } } as never }).where(eq(devices.deviceId, deviceId))
      }
      const mine = await chat(w.leaver, w.here, w.own)
      // A child of a teammate in the leaver's tree, ended before.
      const theirs = crypto.randomUUID()
      await db.insert(sessions).values({ id: theirs, teamId: w.here, rootId: mine, parentId: mine, depth: 1, userId: w.owner, deviceId: w.shared, status: `ended`, endedAt: new Date(), shared: true, sandboxed: true })
      await db.update(sessions).set({ deviceId: w.shared, sandboxed: boxedRoot, shared: true }).where(eq(sessions.id, mine))
      if (how === `left`) await remove(w.leaver, w.leaver, w.here)
      else await deleteAccount(w.leaver)
      expect(await row(mine)).toMatchObject({ status: `ended`, sandboxed: boxedRoot, endReason: how === `left` ? `stopped` : `handed_over` })
      const before = (await db.select().from(sessions).where(eq(sessions.rootId, mine))).length
      const over = { code: `PRECONDITION_FAILED`, message: SANDBOXED_CHAT_OVER }
      for (const [userId, deviceId] of [[w.owner, undefined], [w.owner, owners], [mate, undefined], [mate, mates]] as const) {
        for (const target of [{ sessionId: mine }, { sessionId: theirs }, { parentId: mine }]) {
          await expect(sendSession({ userId, input: { ...target, ...(deviceId ? { deviceId } : {}), text: `go on` } as never })).rejects.toMatchObject(over)
        }
      }
      expect(await db.select().from(sessions).where(eq(sessions.rootId, mine))).toHaveLength(before)
      // Also once its computer is gone from the list.
      await db.delete(devices).where(eq(devices.deviceId, w.shared))
      await expect(sendSession({ userId: w.owner, input: { sessionId: mine, deviceId: owners, text: `go on` } as never })).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
    })
  }

  it(`an agent's chat from the sandbox ends with the account, and the agent goes on in a new one`, async () => {
    const w = await world()
    const theirs = await agent(w.here, w.owner, w.shared)
    const mine = await chat(w.leaver, w.here, w.own)
    await db.update(sessions).set({ deviceId: w.shared, sandboxed: true, shared: true, agentId: theirs.id }).where(eq(sessions.id, mine))
    await db.update(agents).set({ groupChatId: mine }).where(eq(agents.id, theirs.id))
    await deleteAccount(w.leaver)
    expect(await row(mine)).toMatchObject({ status: `ended`, agentId: null })
    expect((await agentRow(theirs.id)).groupChatId).toBeNull()
  })

  it(`an account goes although its device's owner talks to the same agent and app`, async () => {
    const w = await world()
    const theirs = await agent(w.here, w.owner, w.shared)
    const [app] = await db.insert(apps).values({ teamId: w.here, name: `Leave planner`, slug: `leave-${id8()}`, agentId: theirs.id, createdBy: w.owner } as never).returning()
    const talk = async (userId: string) => (await sendSession({ userId, input: { appId: app!.id, text: `hi` } as never })).sessionId
    const [mine, owners] = [await talk(w.leaver), await talk(w.owner)]
    await deleteAccount(w.leaver)
    expect(await row(mine)).toMatchObject({ status: `ended`, userId: w.owner, agentId: null, appId: null })
    expect(await row(owners)).toMatchObject({ status: `queued`, userId: w.owner, agentId: theirs.id, appId: app!.id })
  })

  it(`an app's editor chat from before its agent leaves the app too`, async () => {
    const w = await world()
    const [app] = await db.insert(apps).values({ teamId: w.here, name: `Leave planner`, slug: `leave-${id8()}`, createdBy: w.owner } as never).returning()
    const mine = await chat(w.leaver, w.here, w.shared)
    await db.update(sessions).set({ appId: app!.id }).where(eq(sessions.id, mine))
    await remove(w.leaver, w.leaver, w.here)
    expect(await row(mine)).toMatchObject({ status: `ended`, appId: null })
  })

  it(`an app's editor chat ends once, and who comes back opens a new one`, async () => {
    const w = await world()
    const theirs = await agent(w.here, w.owner, w.shared)
    const [app] = await db.insert(apps).values({ teamId: w.here, name: `Leave planner`, slug: `leave-${id8()}`, agentId: theirs.id, createdBy: w.owner } as never).returning()
    const mine = (await sendSession({ userId: w.leaver, input: { appId: app!.id, text: `hi` } as never })).sessionId
    expect(await row(mine)).toMatchObject({ appId: app!.id, agentId: theirs.id })
    await remove(w.leaver, w.leaver, w.here)
    expect(await row(mine)).toMatchObject({ status: `ended`, appId: null, agentId: null })
    for (let pass = 0; pass < 2; pass++) expect(await endOrphanedSessions({ userIds: [w.leaver] })).toBe(0)
    expect((await lines(mine)).filter((line) => line?.startsWith(`Ended because`))).toHaveLength(1)
    await db.insert(teamMembers).values({ teamId: w.here, userId: w.leaver, role: `member` })
    invalidateMembershipCaches()
    const back = (await sendSession({ userId: w.leaver, input: { agentId: theirs.id, text: `back` } })).sessionId
    expect(back).not.toBe(mine)
    expect(await row(back)).toMatchObject({ userId: w.leaver, appId: app!.id })
    expect(await row(mine)).toMatchObject({ status: `ended` })
  })

  it(`the next pass ends what started while they were leaving`, async () => {
    const w = await world()
    const mine = await chat(w.leaver, w.here, w.shared)
    const elsewhere = await chat(w.leaver, w.there, w.shared)
    await db.delete(teamMembers).where(sql`${teamMembers.userId} = ${w.leaver} AND ${teamMembers.teamId} = ${w.here}`)
    invalidateMembershipCaches()
    expect(await endOrphanedSessions({ userIds: [w.leaver] })).toBe(1)
    expect((await row(mine)).status).toBe(`ended`)
    expect((await lines(mine)).filter((line) => line?.startsWith(`Ended because Lee is no longer in the team.`))).toHaveLength(1)
    expect((await row(elsewhere)).status).not.toBe(`ended`)
  })

  it(`a personal team has no member rows: its owner's sessions and agents there go on`, async () => {
    const me = await user(`Pia`)
    const [own] = await db.insert(teams).values({ name: `Pia`, slug: `leaver-${id8()}`, kind: `personal`, ownerId: me }).returning({ id: teams.id })
    made.teams.push(own!.id)
    invalidateMembershipCaches()
    const device = await box(me, [])
    const mine = await agent(own!.id, me, device)
    const [plain, talk] = [crypto.randomUUID(), crypto.randomUUID()]
    for (const [id, agentId] of [[plain, null], [talk, mine.id]] as const) await db.insert(sessions).values({ id, rootId: id, teamId: own!.id, userId: me, hostUserId: me, deviceId: device, agentId, status: `idle` } as never)
    expect(await endOrphanedSessions({ userIds: [me] })).toBe(0)
    expect(await pauseOwnerlessAgents({ ownerIds: [me] })).toBe(0)
    expect(await row(talk)).toMatchObject({ status: `idle`, agentId: mine.id })
    expect((await row(plain)).status).toBe(`idle`)
    expect(await on(mine.id)).toEqual([true, true])
  })

  it(`leaving and the schedules' tick never block each other`, async () => {
    for (let round = 0; round < 6; round++) {
      const w = await world()
      for (let i = 0; i < 4; i++) await agent(w.here, w.leaver, w.shared)
      const at = Date.now()
      await fireScheduledTriggers(new Date(at), [w.leaver])
      const both = await Promise.allSettled([fireScheduledTriggers(new Date(at + 120_000), [w.leaver]), remove(w.owner, w.leaver, w.here), pauseOwnerlessAgents({ ownerIds: [w.leaver] })])
      expect(both.map((one) => (one.status === `rejected` ? String(one.reason) : `ok`))).toEqual([`ok`, `ok`, `ok`])
    }
  }, 60_000)
})
