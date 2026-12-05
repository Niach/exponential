// @vitest-environment node
// #EXP-2372 (cloud-device.json ZERO-SETUP ONBOARDING) on the REAL migrated
// Postgres: a create named by its team's owner keeps the starter team; the
// guest's register creates `exp://<team>/hello` and queues ONE `repo_clone`
// on the guest; its completion makes the device ready; a reset's second
// register reuses the repository; a member's team is no starter team.
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { cloudDevices, deviceCommands, devices, repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => null,
}))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'cloud_devices' AND column_name = 'starter_repository_id') AS ok
`)
if (!ready.ok) console.info(`[cloud starter.real-db] skipped: ${ready.reason}`)

const { cloudDeviceCloned, cloudDeviceRegistered, starterTeamFor, REPO_CLONE } = await import(`@/lib/cloud/starter`)

/** A dozen round trips plus the starter repository's creation: vitest's
 *  5 s default timed out in the loaded CI migrations job (#4077's run). */
const REAL_DB_TIMEOUT = 30_000

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { users: [] as string[], teams: [] as string[] }

async function user(): Promise<string> {
  const id = `cloudstart-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@cloud.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function team(userId: string, role: `owner` | `member`) {
  const slug = `st-${id8()}`
  const [row] = await db.insert(teams).values({ name: `Starter`, slug }).returning({ id: teams.id })
  made.teams.push(row!.id)
  await db.insert(teamMembers).values({ teamId: row!.id, userId, role })
  return { id: row!.id, slug }
}

async function guest(userId: string, starterTeamId: string | null) {
  const steerId = `cloud-${id8()}`
  const [dev] = await db.insert(devices).values({ userId, deviceId: steerId, label: `Cloud S`, kind: `cloud` }).returning({ id: devices.id })
  const [cloud] = await db
    .insert(cloudDevices)
    .values({ userId, tier: `s`, state: `running`, step: `signingIn`, starterTeamId, deviceRowId: dev!.id })
    .returning({ id: cloudDevices.id })
  return { cloudId: cloud!.id, rowId: dev!.id, deviceId: steerId }
}

const read = async (id: string) => (await db.select().from(cloudDevices).where(eq(cloudDevices.id, id)))[0]!
const commands = (rowId: string) =>
  db.select().from(deviceCommands).where(and(eq(deviceCommands.deviceRowId, rowId), eq(deviceCommands.kind, REPO_CLONE)))

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  for (const id of made.users) await db.execute(sql`DELETE FROM users WHERE id = ${id}`)
})

describe.skipIf(!ready.ok)(`cloud starter repository (real db)`, () => {
  it(`register → repository + repo_clone; cloned → ready; a second register reuses the repository`, async () => {
    const owner = await user()
    const t = await team(owner, `owner`)
    expect(await starterTeamFor(db, owner, t.id)).toBe(t.id)
    const g = await guest(owner, t.id)

    await cloudDeviceRegistered(db, g.cloudId, { rowId: g.rowId, deviceId: g.deviceId })
    const after = await read(g.cloudId)
    expect(after.step).toBe(`repository`)
    const [repo] = await db.select().from(repositories).where(eq(repositories.id, after.starterRepositoryId!))
    expect(repo).toMatchObject({ teamId: t.id, provider: `ecode`, fullName: `${t.slug}/hello`, remoteUrl: `exp://${t.slug}/hello` })
    const [cmd] = await commands(g.rowId)
    expect(cmd).toMatchObject({
      status: `pending`,
      payload: { repositoryId: repo!.id, remote: `exp://${t.slug}/hello`, fullName: `${t.slug}/hello`, defaultBranch: `main` },
    })

    // A re-register mid-clone neither moves the step nor queues twice.
    await cloudDeviceRegistered(db, g.cloudId, { rowId: g.rowId, deviceId: g.deviceId })
    expect(await commands(g.rowId)).toHaveLength(1)

    await cloudDeviceCloned(db, cmd!.id, true, `cloned`)
    expect((await read(g.cloudId)).step).toBeNull()

    // A reset: signing in again → the SAME repository clones again.
    await db.update(cloudDevices).set({ step: `signingIn` }).where(eq(cloudDevices.id, g.cloudId))
    await db.update(deviceCommands).set({ status: `done` }).where(eq(deviceCommands.id, cmd!.id))
    await cloudDeviceRegistered(db, g.cloudId, { rowId: g.rowId, deviceId: g.deviceId })
    const again = await read(g.cloudId)
    expect(again).toMatchObject({ step: `repository`, starterRepositoryId: repo!.id })
    const repos = await db.select().from(repositories).where(eq(repositories.teamId, t.id))
    expect(repos).toHaveLength(1)
    // A failed clone is `cloned` too.
    const pending = (await commands(g.rowId)).find((c) => c.status === `pending`)!
    await cloudDeviceCloned(db, pending.id, false, `unknown command`)
    expect((await read(g.cloudId)).step).toBeNull()
  }, REAL_DB_TIMEOUT)

  it(`no starter team (a member's team): register = ready, nothing queued`, async () => {
    const member = await user()
    const t = await team(member, `member`)
    expect(await starterTeamFor(db, member, t.id)).toBeNull()
    const g = await guest(member, null)
    await cloudDeviceRegistered(db, g.cloudId, { rowId: g.rowId, deviceId: g.deviceId })
    const after = await read(g.cloudId)
    expect(after.step).toBeNull()
    expect(after.starterRepositoryId).toBeNull()
    expect(await commands(g.rowId)).toHaveLength(0)
  }, REAL_DB_TIMEOUT)
})
