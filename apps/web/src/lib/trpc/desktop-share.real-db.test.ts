// #EXP-2305 (Danny 2026-12-02): a desktop app shares with a team like a
// server daemon. Against the REAL migrated Postgres (+ the custom triggers):
// the owner shares their desktop row (no machine key: the desktop app proves
// none yet), the worktree mirror follows, a teammate's device list carries
// it, its CI runner serves the shared team, and a desktop row whose machine
// id has a CLI key pinned still refuses.
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { deviceKeys, devices, deviceWorktrees, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))

vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => null,
}))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'propagate_device_shared_team') AS ok
`)
if (!ready.ok) console.info(`[desktop-share.real-db] skipped: ${ready.reason}`)

const { devicesRouter, visibleDeviceRows } = await import(`@/lib/trpc/devices`)
const { servesTeam } = await import(`@/lib/ci/serves-team`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `dshare-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@share.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}
const ctx = (userId: string) =>
  ({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) }) as never

async function world() {
  const owner = await user()
  const mate = await user()
  const [team] = await db.insert(teams).values({ name: `Erechnung`, slug: `er-${id8()}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values([
    { teamId: team!.id, userId: owner, role: `owner` },
    { teamId: team!.id, userId: mate, role: `member` },
  ])
  const deviceId = `mint-${id8()}`
  const [row] = await db
    .insert(devices)
    .values({ userId: owner, deviceId, label: `mint`, kind: `desktop`, platform: `linux` })
    .returning({ id: devices.id })
  await db.insert(deviceWorktrees).values({ deviceRowId: row!.id, userId: owner, repoFullName: `o/r`, branch: `b` })
  return { owner, mate, teamId: team!.id, deviceId, rowId: row!.id }
}

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`a desktop app shares like a server (#EXP-2305)`, () => {
  it(`shares, mirrors, lists for a teammate, serves the team's CI, unshares`, async () => {
    const w = await world()
    await devicesRouter.createCaller(ctx(w.owner)).setShared({ deviceId: w.deviceId, teamId: w.teamId, shared: true })
    const [row] = await db.select().from(devices).where(eq(devices.id, w.rowId))
    expect(row!.sharedTeamIds).toEqual([w.teamId])
    // The first share turns the sandbox on (#EXP-2231).
    expect(row!.sandbox).toBe(true)
    const [mirror] = await db.select({ ids: deviceWorktrees.sharedTeamIds }).from(deviceWorktrees).where(eq(deviceWorktrees.deviceRowId, w.rowId))
    expect(mirror!.ids).toEqual([w.teamId])
    const visible = await visibleDeviceRows(db as never, w.mate, w.teamId)
    expect(visible.rows.map((r) => r.id)).toContain(w.rowId)
    const served = await db.select({ id: devices.id }).from(devices).where(servesTeam(w.teamId))
    expect(served.map((r) => r.id)).toContain(w.rowId)

    await devicesRouter.createCaller(ctx(w.owner)).setShared({ deviceId: w.deviceId, teamId: w.teamId, shared: false })
    const [after] = await db.select({ ids: deviceWorktrees.sharedTeamIds }).from(deviceWorktrees).where(eq(deviceWorktrees.deviceRowId, w.rowId))
    expect(after!.ids).toEqual([])
  })

  it(`refuses a teammate sharing the owner's desktop`, async () => {
    const w = await world()
    await expect(
      devicesRouter.createCaller(ctx(w.mate)).setShared({ deviceId: w.deviceId, teamId: w.teamId, shared: true })
    ).rejects.toThrow(/not found/i)
  })

  it(`refuses a keyless desktop row whose machine id has a CLI key pinned`, async () => {
    const w = await world()
    await db.insert(deviceKeys).values({ deviceId: w.deviceId, publicKey: `ab`.repeat(32), userId: w.mate } as never)
    await expect(
      devicesRouter.createCaller(ctx(w.owner)).setShared({ deviceId: w.deviceId, teamId: w.teamId, shared: true })
    ).rejects.toThrow(/Update Exponential/)
  })
})
