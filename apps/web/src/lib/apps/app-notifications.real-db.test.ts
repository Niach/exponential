// @vitest-environment node
// #VAPP-356 against the REAL migrated Postgres: an app's schedule runs its
// action on the server, whose `notifications.push` writes the member's inbox
// row with the app's screen (no agent, no session); without the owner's grant
// it sends nothing; the hourly cap, the screen check and the app-only rule hold.
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, isNotNull, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, apps, devices, mcpCalls, messages, notifications, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns
    WHERE table_name = 'notifications' AND column_name = 'app_id') AS ok
`)
if (!ready.ok) console.info(`[app-notifications.real-db] skipped: ${ready.reason}`)

const { APP_NOTIFICATION_LIMITS, sendAppNotification } = await import(`@/lib/apps/app-notifications`)
const { ensureAppAgentInTx } = await import(`@/lib/apps/app-agent`)
const { fireScheduledTriggers } = await import(`@/lib/agents/triggers`)
const { envelopeHash } = await import(`@exponential_app/eui/host/package7`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `app-push-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@app-push.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

const CRON = `0 8 * * *`
const BODY = {
  records: { Log: { fields: { habit: { type: `Text` } } } },
  ports: { exp: { kind: `exponential`, ops: [`notifications.push`] } },
  actions: {
    remind: {
      on: [{ schedule: CRON }],
      params: [],
      uses: [`exp`],
      steps: [{ op: `port`, port: `exp`, call: `notifications.push`, args: { title: `"Time for a walk"`, body: `"Day 4 in a row"`, screen: `"today"`, params: `{"habit": "walk"}` } }],
    },
  },
  screens: [{ template: `today`, title: `Today` }],
}

async function world(grantedTools = [`exponential_notifications_push`]) {
  const owner = await user()
  const member = await user()
  const [row] = await db.insert(teams).values({ name: `App push`, slug: `apppush-${id8()}` }).returning({ id: teams.id })
  const teamId = row!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values([
    { teamId, userId: owner, role: `owner` },
    { teamId, userId: member, role: `member` },
  ])
  await db.insert(devices).values({ userId: owner, deviceId: `dev-${id8()}`, label: `box`, kind: `desktop`, lastSeenAt: new Date(), isDefault: true, sharedTeamIds: [teamId] })
  const unsigned = { format: `exponential-app`, version: 7, kind: `app`, id: `habits`, packageVersion: `1.0.0`, engine: 1, name: `Habits`, body: BODY }
  const envelope = { ...unsigned, hash: envelopeHash(unsigned) }
  const [app] = await db
    .insert(apps)
    .values({ teamId, slug: `habits-${id8()}`, name: `Habits`, headVersion: 1, publishedVersion: 1, publishedBy: owner, createdBy: owner, express: envelope as never, expressHash: envelope.hash, grantedTools })
    .returning({ id: apps.id })
  await db.transaction((tx) => ensureAppAgentInTx(tx, app!.id))
  const [{ agentId }] = (await db.select({ agentId: apps.agentId }).from(apps).where(eq(apps.id, app!.id))) as [{ agentId: string }]
  const triggerId = crypto.randomUUID()
  await db
    .update(agents)
    .set({
      triggers: [{ id: triggerId, enabled: true, kind: `schedule`, cron: CRON, tz: `UTC`, run: { action: `exponential_notifications_push`, args: { title: `x` } } }] as never,
      triggerState: { [triggerId]: { checkedAt: `2026-12-21T07:59:30.000Z` } } as never,
    })
    .where(eq(agents.id, agentId))
  return { owner, member, teamId, appId: app!.id, agentId }
}

const rows = (appId: string) => db.select().from(notifications).where(eq(notifications.appId, appId))
const calls = (appId: string) => db.select().from(mcpCalls).where(eq(mcpCalls.appId, appId))
async function until<T>(read: () => Promise<T[]>, count: number): Promise<T[]> {
  for (let i = 0; i < 200; i++) {
    const found = await read()
    if (found.length >= count) return found
    await new Promise((r) => setTimeout(r, 50))
  }
  return read()
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) {
    await db.execute(sql`DELETE FROM mcp_calls WHERE team_id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
    await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  }
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`an app's own notification (real db)`, () => {
  it(`a due schedule writes the owner's row with the app's screen: no session, no agent message`, async () => {
    const w = await world()
    await fireScheduledTriggers(new Date(`2026-12-21T08:00:30.000Z`))
    const [row] = await until(() => rows(w.appId), 1)
    const [call] = await until(() => calls(w.appId), 1)
    expect(call).toMatchObject({ status: `ok`, tool: `action:remind`, error: null })
    expect(row).toMatchObject({ userId: w.owner, teamId: w.teamId, type: `agent_message`, title: `Habits: Time for a walk`, body: `Day 4 in a row`, appScreen: `today`, appParams: { habit: `walk` }, sessionId: null, issueId: null })
    expect(row!.pushedAt).not.toBeNull()
    expect(row!.emailedAt).not.toBeNull()
    expect(await db.select().from(sessions).where(and(eq(sessions.agentId, w.agentId), isNotNull(sessions.lastActivityAt)))).toEqual([])
    expect(await db.select({ id: messages.id }).from(messages).innerJoin(sessions, eq(sessions.id, messages.sessionId)).where(eq(sessions.agentId, w.agentId))).toEqual([])
  })

  it(`without the owner's grant the run is refused and nothing is sent`, async () => {
    const w = await world([])
    await fireScheduledTriggers(new Date(`2026-12-21T08:00:30.000Z`))
    const [call] = await until(() => calls(w.appId), 1)
    expect(call!.status).not.toBe(`ok`)
    expect(await rows(w.appId)).toEqual([])
  })

  it(`reaches named members only, and says who was skipped`, async () => {
    const w = await world()
    const stranger = await user()
    const out = await sendAppNotification(w.appId, w.owner, { title: `Hi`, to: [w.member, stranger] })
    expect(out).toEqual({ sent: [w.member], skipped: [{ userId: stranger, reason: `notMember` }] })
  })

  it(`refuses a screen the app does not have, and params without a screen`, async () => {
    const w = await world()
    await expect(sendAppNotification(w.appId, w.owner, { title: `Hi`, screen: `nope` })).rejects.toThrow(`nope is not a screen of Habits`)
    await expect(sendAppNotification(w.appId, w.owner, { title: `Hi`, params: { a: 1 } })).rejects.toThrow(`params need a screen`)
  })

  it(`stops at the hourly cap per member`, async () => {
    const w = await world()
    for (let i = 0; i < APP_NOTIFICATION_LIMITS.perHour; i++) expect((await sendAppNotification(w.appId, w.owner, { title: `n${i}` })).sent).toEqual([w.owner])
    expect(await sendAppNotification(w.appId, w.owner, { title: `one more` })).toEqual({ sent: [], skipped: [{ userId: w.owner, reason: `rateLimited` }] })
    expect((await sendAppNotification(w.appId, w.owner, { title: `one more`, to: [w.member] })).sent).toEqual([w.member])
  })
})
