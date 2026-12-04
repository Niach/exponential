// @vitest-environment node
// #EXP-2335: every server end names its path, against the REAL migrated
// Postgres: the relay kill's `reason` (what the device logs) and, for a row
// without its own summary, the server line in its chat naming the cause.
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { and, asc, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, devices, messages, sessions, teamMembers, teams, users } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

const relay = vi.hoisted(() => ({
  kills: [] as Array<{ sessionId: string; reason?: string }>,
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => ({ url: `ws://relay.test`, secret: `s` }),
  relayPostNudge: async () => {},
  relayPostInterrupt: async () => ({ delivered: true }),
  relayPostKill: async (_c: unknown, sessionId: string, _d: unknown, _f: unknown, reason?: string) => {
    relay.kills.push({ sessionId, reason })
    return { delivered: true }
  },
}))
vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'populate_message_session_mirrors') AS ok
`)
if (!ready.ok) console.info(`[kill-reasons.real-db] skipped: ${ready.reason}`)

const { sessionsRouter } = await import(`@/lib/trpc/sessions`)
const { adminRouter } = await import(`@/lib/trpc/admin`)
const { sendSession } = await import(`@/lib/sessions/send`)
const { endHostedSessions } = await import(`@/lib/sessions/lifecycle`)
const { endPrivateConversationsInTx } = await import(`@/lib/agents/group-chat`)
const { endProcessGoneText } = await import(`@exp/eagent/copy`)
const { inSession } = await import(`@/lib/sessions/messages`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(isAdmin = false): Promise<string> {
  const id = `kill-test-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@kill.test`}, true, ${isAdmin}, now(), now())
  `)
  made.users.push(id)
  return id
}
async function team(members: Array<[string, `owner` | `member`]>): Promise<string> {
  const [row] = await db.insert(teams).values({ name: `Kill`, slug: `kill-${id8()}` }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values(members.map(([userId, role]) => ({ teamId: row!.id, userId, role })))
  return row!.id
}
async function device(userId: string, sharedTeamIds: string[] = []): Promise<string> {
  const deviceId = `dev-${id8()}`
  const agentAccounts = { claude: { signedIn: true, email: `me@kill.test`, profiles: [{ id: `p`, signedIn: true, email: `me@kill.test`, active: true }] } }
  await db.insert(devices).values({ userId, deviceId, label: `box`, kind: `server`, version: `0.14.180`, lastSeenAt: new Date(), sharedTeamIds, agentAccounts })
  return deviceId
}
async function chat(values: { teamId: string; userId: string; deviceId: string; shared?: boolean; status?: `running` | `ended` | `idle`; parentId?: string; agentId?: string }): Promise<string> {
  const id = crypto.randomUUID()
  await db.insert(sessions).values({ id, rootId: values.parentId ?? id, depth: values.parentId ? 1 : 0, status: `ended`, ...values } as never)
  return id
}
const ctx = (userId: string) =>
  ({ session: { user: { id: userId }, session: { id: `s` } }, db, request: new Request(`http://x.test`) }) as never
const as = (userId: string) => sessionsRouter.createCaller(ctx(userId))
/** The server lines (system, no card) in a session's chat, oldest first. */
const lines = async (sessionId: string) =>
  (
    await db
      .select({ body: messages.body })
      .from(messages)
      .where(and(inSession(sessionId), eq(messages.authorKind, `system`), sql`${messages.card} IS NULL`))
      .orderBy(asc(messages.createdAt))
  ).map((row) => row.body)

beforeEach(() => {
  relay.kills = []
})
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  if (made.users.length) await db.delete(users).where(inArray(users.id, made.users))
})

describe.skipIf(!ready.ok)(`every end names its path (#EXP-2335)`, () => {
  it(`Stop on a session that never started: \`stopped-unstarted\`, its line says who`, async () => {
    const me = await user()
    const teamId = await team([[me, `owner`]])
    const box = await device(me)
    const started = await sendSession({ userId: me, input: { teamId, deviceId: box, cli: `claude`, account: `p`, text: `work` } })
    await as(me).stop({ sessionId: started.sessionId })
    const [row] = await db.select({ status: sessions.status }).from(sessions).where(eq(sessions.id, started.sessionId))
    expect(row!.status).toBe(`ended`)
    expect(relay.kills).toEqual([{ sessionId: started.sessionId, reason: `stopped-unstarted` }])
    expect(await lines(started.sessionId)).toEqual([`Ended by Tester.`])
  }, 60_000)

  it(`a device's report ends a child: \`device-reported-gone\` and its line; with a reason, that reason`, async () => {
    const me = await user()
    const teamId = await team([[me, `owner`]])
    const box = await device(me)
    const root = await chat({ teamId, userId: me, deviceId: box, status: `running` })
    const gone = await chat({ teamId, userId: me, deviceId: box, parentId: root, status: `running` })
    const stalled = await chat({ teamId, userId: me, deviceId: box, parentId: root, status: `running` })
    await as(me).report({ sessionId: gone, status: `ended` })
    await as(me).report({ sessionId: stalled, status: `ended`, endReason: `stalled` })
    expect(relay.kills).toEqual([
      { sessionId: gone, reason: `device-reported-gone` },
      { sessionId: stalled, reason: `device-reported-stalled` },
    ])
    expect(await lines(gone)).toEqual([endProcessGoneText()])
    // The stall's reason rides its report (FEED-253), no second line.
    expect(await lines(stalled)).toEqual([])
  }, 60_000)

  it(`a child moved to another device: \`moved\``, async () => {
    const me = await user()
    const teamId = await team([[me, `owner`]])
    const [from, to] = [await device(me), await device(me)]
    const root = await sendSession({ userId: me, input: { teamId, deviceId: from, cli: `claude`, account: `p`, text: `work` } })
    await as(me).claim({ sessionId: root.sessionId, deviceId: from })
    const child = await sendSession({ userId: me, input: { parentId: root.sessionId, deviceId: from, text: `a part` } })
    await as(me).claim({ sessionId: child.sessionId, deviceId: from })
    relay.kills = []
    const moved = await sendSession({ userId: me, input: { sessionId: child.sessionId, deviceId: to, text: `go on there` } })
    // A child relocates: it ends here (its moved line), its continuation runs there.
    expect(moved.sessionId).not.toBe(child.sessionId)
    expect(relay.kills).toEqual([{ sessionId: child.sessionId, reason: `moved` }])
  }, 60_000)

  it(`the host left the team: \`left-team\`, with its line`, async () => {
    const owner = await user()
    const host = await user()
    const teamId = await team([[owner, `owner`], [host, `member`]])
    const box = await device(host, [teamId])
    const run = await chat({ teamId, userId: owner, deviceId: box, status: `running`, shared: true })
    expect(await endHostedSessions([run], { actorId: host, deviceLabel: ``, cause: `left` })).toEqual([run])
    expect(relay.kills).toEqual([{ sessionId: run, reason: `left-team` }])
    expect((await lines(run))[0]).toMatch(/^Ended: Tester is no longer in this team/)
  }, 60_000)

  it(`the account hosting a run was deleted: \`host-account-deleted\`, with its line`, async () => {
    const admin = await user(true)
    const owner = await user()
    const host = await user()
    const teamId = await team([[owner, `owner`], [host, `member`]])
    const box = await device(host, [teamId])
    const run = await chat({ teamId, userId: owner, deviceId: box, status: `running`, shared: true })
    await adminRouter.createCaller(ctx(admin)).deleteUser({ userId: host })
    made.users.splice(made.users.indexOf(host), 1)
    const [row] = await db.select({ status: sessions.status }).from(sessions).where(eq(sessions.id, run))
    expect(row!.status).toBe(`ended`)
    expect(relay.kills).toEqual([{ sessionId: run, reason: `host-account-deleted` }])
    expect(await lines(run)).toEqual([`Ended: the account of the machine this session ran on was deleted.`])
  }, 60_000)

  it(`the group-chat move: each ended row of a private conversation says why`, async () => {
    const owner = await user()
    const mate = await user()
    const teamId = await team([[owner, `owner`], [mate, `member`]])
    const box = await device(owner, [teamId])
    const [agent] = await db.insert(agents).values({ teamId, ownerId: owner, deviceId: box, name: `Triage` } as never).returning()
    const theirs = await chat({ teamId, userId: mate, deviceId: box, agentId: agent!.id, status: `idle`, shared: true })
    const child = await chat({ teamId, userId: mate, deviceId: box, parentId: theirs, status: `running`, shared: true })
    const ended: string[] = []
    await db.transaction((tx) => endPrivateConversationsInTx(tx, agent!.id, ended))
    expect(ended.sort()).toEqual([theirs, child].sort())
    const line = `Ended: this agent now talks in its team's group chat. This conversation stays readable.`
    expect(await lines(theirs)).toEqual([line])
    expect(await lines(child)).toEqual([line])
  }, 60_000)
})
