// #EXP-2363 (fixtures/cloud-device.json): the cloud device's actions against
// the REAL migrated Postgres (+ the custom triggers): the one-per-person
// index, Queued without a host, a fresh host's room, the event log, the guest
// install token → session → `cloud` register → the device link, the share
// mirror that lets a teammate see (but not operate) it, hours carried over a
// delete, and the admin's comp grants.
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import {
  cliInstallTokens,
  cloudDeviceEvents,
  cloudDevices,
  cloudEntitlements,
  cloudHosts,
  devices,
  teamMembers,
  teams,
} from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { CLOUD_DEVICE } from "@exp/domain-contract/cloud-device"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))

vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => null,
}))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'propagate_cloud_device_share') AS ok
`)
if (!ready.ok) console.info(`[cloud.real-db] skipped: ${ready.reason}`)

const { cloudRouter } = await import(`@/lib/trpc/cloud`)
const { devicesRouter } = await import(`@/lib/trpc/devices`)
const { adminRouter } = await import(`@/lib/trpc/admin`)
const { claimInstallToken, bindCloudSession } = await import(`@/lib/auth/cli-install-token`)
const { runCloudAction, sqlCloudStore } = await import(`@/lib/cloud/devices`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[], hosts: [] as string[] }
const DOCTOR = { checkedAt: `2026-12-03T19:00:00.000Z`, items: [] }

async function user(admin = false): Promise<string> {
  const id = `cloud-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@cloud.test`}, true, ${admin}, now(), now())
  `)
  made.users.push(id)
  return id
}
const ctx = (userId: string, sessionId?: string) =>
  ({
    session: { user: { id: userId }, ...(sessionId ? { session: { id: sessionId } } : {}) },
    db,
    request: new Request(`http://x.test`),
  }) as never
const cloud = (userId: string) => cloudRouter.createCaller(ctx(userId))

async function world() {
  const owner = await user()
  const mate = await user()
  const stranger = await user()
  const admin = await user(true)
  const [team] = await db.insert(teams).values({ name: `Cloud`, slug: `cl-${id8()}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values([
    { teamId: team!.id, userId: owner, role: `owner` },
    { teamId: team!.id, userId: mate, role: `member` },
  ])
  return { owner, mate, stranger, admin, teamId: team!.id }
}

const refusal = (key: keyof typeof CLOUD_DEVICE.refusals) => ({
  code: CLOUD_DEVICE.refusals[key].code,
  message: CLOUD_DEVICE.refusals[key].copy,
})

afterAll(async () => {
  if (!ready.ok) return
  if (made.hosts.length) await db.execute(sql`DELETE FROM cloud_hosts WHERE id IN ${sql.raw(`('${made.hosts.join(`','`)}')`)}`)
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`cloud devices on the real database (#EXP-2363)`, () => {
  it(`a comp grant, a Queued create, one per person, the event log`, async () => {
    const w = await world()
    await expect(cloud(w.owner).create()).rejects.toMatchObject(refusal(`noEntitlement`))
    await expect(
      adminRouter.createCaller(ctx(w.owner)).grantCloudEntitlement({ userId: w.owner, tier: `s` })
    ).rejects.toMatchObject({ code: `FORBIDDEN` })
    const { id: grant } = await adminRouter.createCaller(ctx(w.admin)).grantCloudEntitlement({ userId: w.owner, tier: `m` })

    // No host anywhere this test knows of may have room: Queued.
    const created = await cloud(w.owner).create()
    expect(created.device).toMatchObject({ userId: w.owner, tier: `m`, state: `creating`, step: `reserving` })
    expect(created.device).not.toHaveProperty(`hostId`)
    expect(created.device).not.toHaveProperty(`flags`)
    await expect(cloud(w.owner).create()).rejects.toMatchObject(refusal(`alreadyExists`))

    const events = await db.select().from(cloudDeviceEvents).where(eq(cloudDeviceEvents.cloudDeviceId, created.device.id as string))
    expect(events).toMatchObject([{ kind: `action`, name: `create`, toState: `creating`, actorUserId: w.owner, handledAt: null }])
    // The guest's one-time token, marked with its device.
    const tokens = await db.select().from(cliInstallTokens).where(eq(cliInstallTokens.cloudDeviceId, created.device.id as string))
    expect(tokens).toHaveLength(1)

    const status = await cloud(w.owner).status()
    expect(status.entitlement).toMatchObject({ tier: `m`, source: `comp` })
    expect(status.device).toMatchObject({ id: created.device.id })

    const detail = await adminRouter.createCaller(ctx(w.admin)).cloudOfUser({ userId: w.owner })
    expect(detail.entitlements.map((e) => e.id)).toEqual([grant])
    await adminRouter.createCaller(ctx(w.admin)).revokeCloudEntitlement({ id: grant })
    expect((await cloud(w.owner).status()).entitlement).toBeNull()
  })

  it(`a grant counts at once, also when the app's clock is behind the database's (#EXP-2732)`, async () => {
    const w = await world()
    vi.useFakeTimers({ toFake: [`Date`], now: Date.now() - 60_000 })
    try {
      await adminRouter.createCaller(ctx(w.admin)).grantCloudEntitlement({ userId: w.owner, tier: `s` })
      expect((await cloud(w.owner).create()).device).toMatchObject({ userId: w.owner, state: `creating` })
    } finally {
      vi.useRealTimers()
    }
  })

  it(`a fresh host with room: the create is not queued`, async () => {
    const w = await world()
    await db.insert(cloudEntitlements).values({ userId: w.owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const [host] = await db
      .insert(cloudHosts)
      .values({
        name: `test-${id8()}`,
        publicKey: `ab`.repeat(32),
        capacity: { vcpu: 16, ramMb: 65_536, diskGb: 1_000 },
        lastSeenAt: new Date(),
      })
      .returning({ id: cloudHosts.id })
    made.hosts.push(host!.id)
    const { queued } = await cloud(w.owner).create()
    expect(queued).toBe(false)
  })

  it(`the guest registers \`cloud\` off its token, links the device, and shares like a device`, async () => {
    const w = await world()
    await db.insert(cloudEntitlements).values({ userId: w.owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const { device, installToken } = await db.transaction((tx) =>
      runCloudAction(sqlCloudStore(tx), { action: `create`, callerId: w.owner })
    )
    const claim = await claimInstallToken(db, installToken)
    expect(claim).toEqual({ userId: w.owner, cloudDeviceId: device.id, signedInWith: null })
    const sessionId = `sess-${id8()}`
    await bindCloudSession(db, device.id, sessionId)

    // An ordinary sign-in may not claim the kind.
    await expect(
      devicesRouter.createCaller(ctx(w.owner, `other-${id8()}`)).register({ doctor: DOCTOR, deviceId: `vm-${id8()}`, label: `vm`, kind: `cloud` })
    ).rejects.toMatchObject({ code: `FORBIDDEN` })

    // The guest's session registers `cloud` whatever it claims.
    const deviceId = `vm-${id8()}`
    await devicesRouter.createCaller(ctx(w.owner, sessionId)).register({ doctor: DOCTOR, deviceId, label: `vm`, kind: `server` })
    const [row] = await db.select().from(devices).where(and(eq(devices.userId, w.owner), eq(devices.deviceId, deviceId)))
    expect(row!.kind).toBe(`cloud`)
    const [linked] = await db.select().from(cloudDevices).where(eq(cloudDevices.id, device.id))
    expect(linked!.deviceRowId).toBe(row!.id)

    // A stranger: it does not exist. A teammate before the share: neither.
    await expect(cloud(w.stranger).suspend({ id: device.id })).rejects.toMatchObject(refusal(`notFound`))
    await expect(cloud(w.mate).suspend({ id: device.id })).rejects.toMatchObject(refusal(`notFound`))
    // The share reaches the mirror (the shape's arm): a teammate sees it, may not operate it.
    await db.update(devices).set({ sharedTeamIds: [w.teamId] }).where(eq(devices.id, row!.id))
    const [mirror] = await db.select({ ids: cloudDevices.sharedTeamIds }).from(cloudDevices).where(eq(cloudDevices.id, device.id))
    expect(mirror!.ids).toEqual([w.teamId])
    await expect(cloud(w.mate).suspend({ id: device.id })).rejects.toMatchObject(refusal(`wrongOwner`))
  })

  it(`suspend, restart without room, delete; the hours carry over to the next create`, async () => {
    const w = await world()
    await db.insert(cloudEntitlements).values({ userId: w.owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const { device } = await cloud(w.owner).create()
    const id = device.id as string
    await expect(cloud(w.owner).suspend({ id })).rejects.toMatchObject({
      code: `PRECONDITION_FAILED`,
      message: `Not possible while the device is creating`,
    })
    await db.update(cloudDevices).set({ state: `running`, activeSeconds: 61 * 3600 }).where(eq(cloudDevices.id, id))
    expect((await cloud(w.owner).suspend({ id })).device).toMatchObject({ state: `suspended` })
    await expect(cloud(w.owner).restart({ id })).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
    expect((await cloud(w.owner).delete({ id })).device).toMatchObject({ state: `deleted` })
    await expect(cloud(w.owner).delete({ id })).rejects.toMatchObject(refusal(`notFound`))
    // A delete never restarts the period's hours.
    await expect(cloud(w.owner).create()).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
    const names = (await db.select({ name: cloudDeviceEvents.name }).from(cloudDeviceEvents).where(eq(cloudDeviceEvents.cloudDeviceId, id))).map((e) => e.name)
    expect(names.sort()).toEqual([`create`, `delete`, `suspend`])
  })
})
