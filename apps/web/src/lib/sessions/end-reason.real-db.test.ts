// #EXP-2583 (eagent fixtures/end-reasons.json): an ended row says why, from
// its end path and its state as it flips. Real-DB.
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { sessionEndReasonValues } from "@exp/db-schema/domain"
import { SESSION_END_REASONS } from "@exp/eagent/end-reason"
import { db } from "@/db/connection"
import { sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/steer`, () => ({
  relayDisconnect: async () => true,
  getSteerRelayConfig: () => null,
  relayPostNudge: async () => {},
  relayPostKill: async () => {},
  relayPostInterrupt: async () => {},
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetSessionMessageNotify: () => {},
  notifySessionBlocked: () => {},
}))

const ready = await probeRealDb(
  `SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'sessions' AND column_name = 'end_reason') AS ok`
)
if (!ready.ok) console.info(`[end-reason.real-db] skipped: ${ready.reason}`)

const { endRowsInTx } = await import(`@/lib/sessions/lifecycle`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

it(`the stored values are the fixture's`, () => {
  expect([...sessionEndReasonValues]).toEqual([...SESSION_END_REASONS])
})

describe.skipIf(!ready.ok)(`sessions.end_reason (#EXP-2583)`, () => {
  it(`done with its own report, usage under a wall, stopped by a parent's End, gone without a reason`, async () => {
    const owner = `endr-${id8()}`
    await db.execute(sql`
      INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
      VALUES (${owner}, 'Tester', ${`${owner}@endr.test`}, true, false, now(), now())
    `)
    made.users.push(owner)
    const [team] = await db.insert(teams).values({ name: `End`, slug: `endr-${id8()}` }).returning({ id: teams.id })
    made.teams.push(team!.id)
    await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
    const rootId = crypto.randomUUID()
    const row = async (blocked: unknown = null) => {
      const id = crypto.randomUUID()
      const isRoot = id === rootId
      await db.insert(sessions).values({
        id,
        rootId,
        parentId: isRoot ? null : rootId,
        depth: isRoot ? 0 : 1,
        teamId: team!.id,
        userId: owner,
        deviceId: `dev`,
        status: `idle`,
        blocked,
      } as never)
      return id
    }
    await db.insert(sessions).values({ id: rootId, rootId, teamId: team!.id, userId: owner, deviceId: `dev`, status: `idle` } as never)
    const reported = await row()
    const walled = await row({ kind: `rate_limit`, agent: `claude`, window: `session`, resetsAt: null, since: new Date().toISOString() })
    const cascaded = await row()
    const gone = await row()
    const tree = (id: string) => ({ id, parentId: rootId, depth: 1, agentId: null, busy: false, subagentKey: null })
    await db.transaction(async (tx) => {
      await endRowsInTx(tx, [tree(reported)], { id: reported, summary: `Shipped.` })
      await endRowsInTx(tx, [tree(walled), tree(cascaded)], null, `killed`)
      await endRowsInTx(tx, [tree(gone)], null, null, null, `Its process went away.`)
    })
    const reason = async (id: string) => (await db.select({ r: sessions.endReason }).from(sessions).where(eq(sessions.id, id)))[0]!.r
    expect(await reason(reported)).toBe(`done`)
    expect(await reason(walled)).toBe(`usage`)
    expect(await reason(cascaded)).toBe(`stopped`)
    expect(await reason(gone)).toBe(`gone`)
  })
})
