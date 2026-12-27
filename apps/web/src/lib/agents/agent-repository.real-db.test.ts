// @vitest-environment node
// #FEED-364 + #FEED-365 against the REAL migrated Postgres (triggers
// applied): a team agent's repository (agent-settings.json `repository`),
// a trigger that keeps failing pauses itself (`triggerFailures`), and every
// app gets its agent (apps.json `agentSlot`).
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, apps, devices, repositories, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { agentRunner, withAgentRunner } from "@/lib/agents/runner"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))

process.env.BETTER_AUTH_SECRET ||= `agent-repository-test-secret-0123456789`

const notices: Array<{ ownerId: string; title: string; body: string }> = []
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => null,
  relayPostNudge: async () => ({ delivered: false }),
  relayPostKill: async () => ({ delivered: false }),
  relayPostInterrupt: async () => ({ delivered: false }),
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
  notifySessionAsk: async () => {},
  notifyAutomationPaused: async () => {},
  notifyTriggerPaused: async (args: { ownerId: string; title: string; body: string }) => {
    notices.push(args)
  },
}))

const ready = await probeRealDb(`SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'agents' AND column_name = 'repository_id') AS ok`)
if (!ready.ok) console.info(`[agent-repository.real-db] skipped: ${ready.reason}`)

const { agentsRouter } = await import(`@/lib/trpc/agents`)
const { appsRouter } = await import(`@/lib/trpc/apps`)
const { postAgentInputInTx } = await import(`@/lib/agents/triggers`)
const { noteTriggerFailure, noteReportedFailure } = await import(`@/lib/agents/trigger-failures`)
const { backfillAppAgents } = await import(`@/lib/apps/app-agent`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

const ctx = (userId: string) => ({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) }) as never

async function user(): Promise<string> {
  const id = `agrepo-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@agrepo.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function world() {
  const owner = await user()
  const [team] = await db.insert(teams).values({ name: `Repo agents`, slug: `agrepo-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values([{ teamId, userId: owner, role: `owner` }])
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server`, isDefault: true, lastSeenAt: new Date() })
  const [repo] = await db.insert(repositories).values({ teamId, fullName: `acme/${id8()}` }).returning({ id: repositories.id })
  return { owner, teamId, deviceId, repoId: repo!.id }
}

const agentRow = async (id: string) => (await db.select().from(agents).where(eq(agents.id, id)))[0]!

describe.skipIf(!ready.ok)(`a team agent's repository (#FEED-365)`, () => {
  it(`its conversations start in the repository; a change ends them and the next starts there`, async () => {
    const w = await world()
    const api = agentsRouter.createCaller(ctx(w.owner))
    const { agent } = await api.create({ teamId: w.teamId, name: `Autotax`, deviceId: w.deviceId, repositoryId: w.repoId })
    expect((await api.get({ id: agent.id })).agent.repositoryId).toBe(w.repoId)
    await db.transaction((tx) => postAgentInputInTx(tx, agent as never, w.owner, `hello`, { triggerId: null, eventId: null, name: null }))
    const [first] = await db.select().from(sessions).where(and(eq(sessions.agentId, agent.id), eq(sessions.userId, w.owner)))
    expect(first!.repositoryId).toBe(w.repoId)

    await api.update({ id: agent.id, repositoryId: null })
    const ended = (await db.select().from(sessions).where(eq(sessions.id, first!.id)))[0]!
    expect(ended).toMatchObject({ status: `ended`, agentId: null })
    const fresh = await agentRow(agent.id)
    expect(fresh.repositoryId).toBeNull()
    await db.transaction((tx) => postAgentInputInTx(tx, fresh, w.owner, `again`, { triggerId: null, eventId: null, name: null }))
    const [second] = await db.select().from(sessions).where(and(eq(sessions.agentId, agent.id), eq(sessions.userId, w.owner)))
    expect(second!.id).not.toBe(first!.id)
    expect(second!.repositoryId).toBeNull()
  })

  it(`refuses another team's repository`, async () => {
    const w = await world()
    const other = await world()
    const api = agentsRouter.createCaller(ctx(w.owner))
    await expect(api.create({ teamId: w.teamId, name: `Bot`, deviceId: w.deviceId, repositoryId: other.repoId })).rejects.toThrow(/Pick a repository of this team/)
  })
})

describe.skipIf(!ready.ok)(`the legacy runner fields land in defaults (#EXP-2715)`, () => {
  it(`create and update map deviceId / cli / account onto defaults and answer them back`, async () => {
    const w = await world()
    const api = agentsRouter.createCaller(ctx(w.owner))
    // What the floor clients still send (AgentsApi.swift / .kt, crates/api agents.rs).
    const { agent } = await api.create({ teamId: w.teamId, name: `Legacy`, deviceId: w.deviceId, cli: `claude`, account: `home` })
    expect(agent).toMatchObject({ deviceId: w.deviceId, cli: `claude`, account: `home`, model: null })
    expect((await agentRow(agent.id)).defaults).toEqual({ deviceId: w.deviceId, cli: `claude`, account: `home`, model: null })

    const updated = (await api.update({ id: agent.id, account: `work` })).agent
    expect(updated).toMatchObject({ deviceId: w.deviceId, account: `work` })
    expect((await agentRow(agent.id)).defaults).toEqual({ deviceId: w.deviceId, cli: `claude`, account: `work`, model: null })
    // A rename leaves the picks alone.
    await api.update({ id: agent.id, name: `Renamed` })
    expect((await agentRow(agent.id)).defaults).toEqual({ deviceId: w.deviceId, cli: `claude`, account: `work`, model: null })
    expect((await api.list({ teamId: w.teamId })).agents.find((row) => row.id === agent.id)).toMatchObject({ deviceId: w.deviceId, account: `work` })
  })
})

describe.skipIf(!ready.ok)(`a failing trigger pauses itself (#FEED-365)`, () => {
  it(`three identical failures switch it off and tell the owner once; a different one starts over`, async () => {
    const w = await world()
    const trigger = { id: crypto.randomUUID(), enabled: true, kind: `schedule` as const, cron: `0 9 * * *`, tz: `UTC` }
    const [agent] = await db.insert(agents).values({ teamId: w.teamId, name: `Daily`, defaults: { deviceId: w.deviceId, cli: null, account: null, model: null }, ownerId: w.owner, triggers: [trigger] }).returning()
    notices.length = 0
    expect(await noteTriggerFailure(agent!.id, trigger.id, `no device`)).toBe(false)
    expect(await noteTriggerFailure(agent!.id, trigger.id, `the post failed`)).toBe(false)
    expect((await agentRow(agent!.id)).triggerState[trigger.id]).toMatchObject({ failReason: `the post failed`, failCount: 1 })
    expect(await noteTriggerFailure(agent!.id, trigger.id, `the post failed`)).toBe(false)
    expect(await noteTriggerFailure(agent!.id, trigger.id, `The post failed`)).toBe(true)
    const paused = await agentRow(agent!.id)
    expect(paused.triggers[0]!.enabled).toBe(false)
    expect(notices).toEqual([{ teamId: w.teamId, ownerId: w.owner, title: `Daily: Every day at 09:00 (UTC) is paused`, body: `It failed 3 times in a row: The post failed` }])
    // Paused: nothing more is counted.
    expect(await noteTriggerFailure(agent!.id, trigger.id, `The post failed`)).toBe(false)
    expect(notices).toHaveLength(1)
    // Switched back on: a clean count.
    await agentsRouter.createCaller(ctx(w.owner)).update({ id: agent!.id, triggers: [{ ...trigger, enabled: true }] })
    expect((await agentRow(agent!.id)).triggerState[trigger.id]?.failCount ?? null).toBeNull()
  })

  it(`the woken agent's own trigger.failed counts; a stranger's session does not`, async () => {
    const w = await world()
    const trigger = { id: crypto.randomUUID(), enabled: true, kind: `schedule` as const, cron: `0 9 * * *` }
    const [agent] = await db.insert(agents).values({ teamId: w.teamId, name: `Tax`, defaults: { deviceId: w.deviceId, cli: null, account: null, model: null }, ownerId: w.owner, triggers: [trigger] }).returning()
    await db.transaction((tx) => postAgentInputInTx(tx, agent!, w.owner, `tick`, { triggerId: trigger.id, eventId: null, name: null }))
    const [convo] = await db.select().from(sessions).where(eq(sessions.agentId, agent!.id))
    expect(await noteReportedFailure(convo!.id, { triggerId: trigger.id, reason: `cannot read instructions.md` })).toBe(false)
    expect((await agentRow(agent!.id)).triggerState[trigger.id]).toMatchObject({ failCount: 1 })
    // Not one of its triggers: nothing.
    expect(await noteReportedFailure(convo!.id, { triggerId: crypto.randomUUID(), reason: `x` })).toBe(false)
    expect((await agentRow(agent!.id)).triggerState[trigger.id]).toMatchObject({ failCount: 1 })
  })
})

describe.skipIf(!ready.ok)(`every app has its agent (#FEED-364)`, () => {
  it(`ensureAgent creates an old app's agent once, on the creator's shared default device`, async () => {
    const w = await world()
    await db.update(devices).set({ sharedTeamIds: [w.teamId] }).where(eq(devices.deviceId, w.deviceId))
    const [app] = await db.insert(apps).values({ teamId: w.teamId, slug: `autotax-${id8()}`, name: `Autotax`, createdBy: w.owner }).returning()
    expect(app!.agentId).toBeNull()
    const api = appsRouter.createCaller(ctx(w.owner))
    const first = await api.ensureAgent({ id: app!.id })
    expect(first.created).toBe(true)
    const again = await api.ensureAgent({ id: app!.id })
    expect(again).toMatchObject({ agentId: first.agentId, created: false })
    expect(withAgentRunner(await agentRow(first.agentId))).toMatchObject({ name: `Autotax`, ownerId: w.owner, deviceId: w.deviceId, role: `agent` })
  })

  it(`the boot backfill gives every agentless app one; an unshared default device leaves the slot empty`, async () => {
    const w = await world()
    const [app] = await db.insert(apps).values({ teamId: w.teamId, slug: `old-${id8()}`, name: `Old`, createdBy: w.owner }).returning()
    await backfillAppAgents([w.teamId])
    const [after] = await db.select().from(apps).where(eq(apps.id, app!.id))
    expect(after!.agentId).not.toBeNull()
    expect(agentRunner(await agentRow(after!.agentId!)).deviceId).toBe(``)
  })
})
