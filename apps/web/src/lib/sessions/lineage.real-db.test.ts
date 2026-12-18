// @vitest-environment node
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices, sessions, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2804, against the REAL migrated Postgres: what `sessions.send`
// stores in `lineage_root_id` (a person's root = its own id; a root a
// session starts = the caller's lineage, two levels deep; a child = its
// root's), and that no input carries one in.

vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))
vi.mock(`@/lib/integrations/notifications`, () => ({
  notifySessionAsk: async () => {},
  fireAndForgetSessionMessageNotify: () => {},
  notifySessionBlocked: async () => {},
  fireAndForgetAssignmentNotify: () => {},
  fireAndForgetIssueMentionNotify: () => {},
}))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns
    WHERE table_name = 'sessions' AND column_name = 'lineage_root_id') AS ok
`)
if (!ready.ok) console.info(`[lineage.real-db] skipped: ${ready.reason}`)

const { sendSession } = await import(`@/lib/sessions/send`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function world() {
  const owner = `lineage-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@lineage.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const [team] = await db.insert(teams).values({ name: `Lineage`, slug: `lineage-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
  const deviceId = `dev-${id8()}`
  await db.insert(devices).values({ userId: owner, deviceId, label: `box`, kind: `server` })
  return { owner, teamId, deviceId }
}

const lineage = async (id: string) =>
  (await db.select({ lineageRootId: sessions.lineageRootId }).from(sessions).where(eq(sessions.id, id)).limit(1))[0]!.lineageRootId

describe.skipIf(!ready.ok)(`sessions.lineage_root_id at insert`, () => {
  it(`a person's root = its own id; session-started roots follow the caller; a child = its root's`, async () => {
    const w = await world()
    const start = (callerSessionId: string | null, input: Record<string, unknown> = {}) =>
      sendSession({
        userId: w.owner,
        input: { teamId: w.teamId, deviceId: w.deviceId, text: `go`, ...input } as never,
        ...(callerSessionId ? { viaMcp: true, callerSessionId } : {}),
      }).then((r) => r.sessionId)

    const a = await start(null)
    expect(await lineage(a)).toBe(a)
    // A starts root B; B starts root C: C's lineage = A.
    const b = await start(a)
    expect(await lineage(b)).toBe(a)
    const c = await start(b)
    expect(await lineage(c)).toBe(a)
    // A child of C (and a root its child starts) stays in A's lineage.
    const child = (await sendSession({ userId: w.owner, input: { parentId: c, text: `part` } })).sessionId
    expect(await lineage(child)).toBe(a)
    expect(await lineage(await start(child))).toBe(a)
  })

  it(`never takes one from the input`, async () => {
    const w = await world()
    const other = crypto.randomUUID()
    const root = (
      await sendSession({ userId: w.owner, input: { teamId: w.teamId, deviceId: w.deviceId, text: `go`, lineageRootId: other } as never })
    ).sessionId
    expect(await lineage(root)).toBe(root)
    const child = (await sendSession({ userId: w.owner, input: { parentId: root, text: `x`, lineageRootId: other } as never })).sessionId
    expect(await lineage(child)).toBe(root)
  })
})
