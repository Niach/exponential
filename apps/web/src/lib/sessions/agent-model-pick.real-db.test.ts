// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, devices, sessions, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2696 (new-composer.json BOTTOM ROW: an agent's model is a pick unless
// its definition pins one): `sessions.send({agentId, model, effort})` sets
// them on the conversation, created or resumed, before the turn's message
// posts; an agent pinning its model refuses another. Against the REAL
// migrated Postgres.

process.env.BETTER_AUTH_SECRET ||= `agent-model-pick-test-secret-0123456789abcdef`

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
if (!ready.ok) console.info(`[agent-model-pick.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function world(pinned: string | null = null) {
  const me = `pick-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${me}, 'Tester', ${`${me}@pick.test`}, true, false, now(), now())
  `)
  made.users.push(me)
  const [personal] = await db
    .insert(teams)
    .values({ name: `Personal`, slug: `pick-${id8()}`, kind: `personal`, ownerId: me })
    .returning({ id: teams.id })
  made.teams.push(personal!.id)
  invalidateMembershipCaches()
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: me, deviceId, label: `mac`, kind: `desktop` })
  const [assistant] = await db
    .insert(agents)
    .values({
      teamId: personal!.id,
      name: `Assistant`,
      instructions: ``,
      triggers: [],
      defaults: { deviceId, cli: null, account: null, model: pinned ?? null },
      ownerId: me,
      role: `assistant`,
    })
    .returning()
  return { me, assistant: assistant! }
}

const conversation = async (id: string) => (await db.select().from(sessions).where(eq(sessions.id, id)))[0]!

describe.skipIf(!ready.ok)(`#EXP-2696 an agent's model pick rides the message`, () => {
  it(`the first message creates the conversation on the picked model and effort`, async () => {
    const w = await world()
    const sent = await sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `Hi.`, model: `sonnet`, effort: `high` } })
    expect(await conversation(sent.sessionId)).toMatchObject({ model: `sonnet`, effort: `high` })
  })

  it(`a later message moves the resumed conversation; none named leaves it`, async () => {
    const w = await world()
    const first = await sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `Hi.` } })
    const before = await conversation(first.sessionId)
    const second = await sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `Again.`, model: `haiku` } })
    expect(second.sessionId).toBe(first.sessionId)
    expect((await conversation(first.sessionId)).model).toBe(`haiku`)
    expect((await conversation(first.sessionId)).effort).toBe(before.effort)
    await sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `Once more.` } })
    expect((await conversation(first.sessionId)).model).toBe(`haiku`)
  })

  it(`refuses a model outside the agent's vocabulary, and another model of a pinned agent`, async () => {
    const w = await world()
    await expect(
      sendSession({ userId: w.me, input: { agentId: w.assistant.id, text: `Hi.`, model: `gpt-5` } })
    ).rejects.toThrow()
    const pinned = await world(`opus`)
    await expect(
      sendSession({ userId: pinned.me, input: { agentId: pinned.assistant.id, text: `Hi.`, model: `sonnet` } })
    ).rejects.toThrow(/its model is set in the agent's settings/)
    // Its own model is no change.
    const ok = await sendSession({ userId: pinned.me, input: { agentId: pinned.assistant.id, text: `Hi.`, model: `opus` } })
    expect((await conversation(ok.sessionId)).model).toBe(`opus`)
  })
})
