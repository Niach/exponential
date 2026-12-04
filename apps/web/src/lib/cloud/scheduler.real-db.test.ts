// @vitest-environment node
// #EXP-2366: the scheduler on the REAL migrated Postgres with fake hosts on
// a REAL WebSocket: a create placed and booted (the disk key sealed in the
// vault, a fresh install token), the hours from host meters, idle suspend,
// a session send's wake + resume, the refusal a send gets with the hours
// used up, a new period, the nightly backup, a lost host (its device
// restored from the backup on another host, the old copy stopped when it
// comes back), the miner audit and the delete.
import { afterAll, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import {
  cliInstallTokens,
  cloudDeviceEvents,
  cloudDevices,
  cloudEntitlements,
  cloudHosts,
  cloudImages,
  devices,
  sessions,
  teamMembers,
  teams,
} from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { FakeHost, serveHub, until } from "@/test/cloud-fake-host"

vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => null,
}))
vi.mock(`@/lib/pull-requests`, () => ({ syncPullRequestBodies: async () => {} }))
vi.mock(`@/lib/integrations/notifications`, () => ({
  notifySessionAsk: async () => {},
  fireAndForgetSessionMessageNotify: () => {},
  fireAndForgetPrNotify: () => {},
  notifySessionBlocked: async () => {},
}))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'cloud_devices' AND column_name = 'disk_key_ciphertext') AS ok
`)
if (!ready.ok) console.info(`[cloud scheduler.real-db] skipped: ${ready.reason}`)

const { CloudHostHub } = await import(`@/lib/cloud/hub`)
const { reconcileCloud, sqlHubStore } = await import(`@/lib/cloud/scheduler`)
const { runCloudAction, sqlCloudStore } = await import(`@/lib/cloud/devices`)
const { wakeCloudDeviceForSend } = await import(`@/lib/cloud/wake`)
const { cloudDiskKeySlot, openSecret } = await import(`@/lib/emcp/vault`)
const { sendSession } = await import(`@/lib/sessions/send`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { users: [] as string[], hosts: [] as string[], teams: [] as string[], image: null as string | null }
const cleanups: Array<() => Promise<void> | void> = []
const MIN = 60_000

afterAll(async () => {
  for (const c of cleanups.splice(0)) await c()
  if (!ready.ok) return
  if (made.users.length) {
    await db.execute(sql`DELETE FROM cloud_devices WHERE user_id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
    await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
  }
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.hosts.length) await db.execute(sql`DELETE FROM cloud_hosts WHERE id IN ${sql.raw(`('${made.hosts.join(`','`)}')`)}`)
  if (made.image) await db.delete(cloudImages).where(eq(cloudImages.id, made.image))
})

async function user(): Promise<string> {
  const id = `cloudsch-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@cloud.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function registerHost(fake: FakeHost): Promise<string> {
  const [row] = await db.insert(cloudHosts).values({ name: fake.name, publicKey: fake.publicKeyHex }).returning({ id: cloudHosts.id })
  made.hosts.push(row!.id)
  return row!.id
}

async function image(): Promise<string> {
  const [existing] = await db
    .select({ version: cloudImages.version })
    .from(cloudImages)
    .where(and(eq(cloudImages.isDefault, true), sql`${cloudImages.retiredAt} IS NULL`))
  if (existing) return existing.version
  const version = `test-${id8()}`
  const [row] = await db
    .insert(cloudImages)
    .values({ version, kernelSha256: `0`.repeat(64), rootfsSha256: `0`.repeat(64), isDefault: true })
    .returning({ id: cloudImages.id })
  made.image = row!.id
  return version
}

const deviceRow = async (id: string) => (await db.select().from(cloudDevices).where(eq(cloudDevices.id, id)))[0]!
const eventsOf = async (id: string) =>
  db.select().from(cloudDeviceEvents).where(eq(cloudDeviceEvents.cloudDeviceId, id)).orderBy(cloudDeviceEvents.createdAt)

describe.skipIf(!ready.ok)(`the cloud scheduler on the real database (#EXP-2366)`, () => {
  it(`places, boots, meters, suspends, wakes, backs up, survives a lost host, deletes`, async () => {
    const version = await image()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const scope = { userIds: [owner] }

    // A hub of the test's own over a real socket; nothing else kicks it.
    // One clock for the hub and the hosts: the test moves it.
    let clock = new Date()
    const hub = new CloudHostHub(sqlHubStore(), { log: () => {}, now: () => clock })
    const server = await serveHub(hub)
    cleanups.push(() => server.close())
    const one = new FakeHost(`test-${id8()}`)
    one.clock = () => clock.getTime()
    const h1 = await registerHost(one)
    cleanups.push(() => one.close())
    await one.connect(server.url)
    await until(() => hub.connected(h1))
    expect((await db.select().from(cloudHosts).where(eq(cloudHosts.id, h1)))[0]!.capacity).toEqual({ vcpu: 16, ramMb: 65536, diskGb: 1000 })

    // ── create: placed on the connected host, booted ──────────────────
    const { device } = await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `create`, callerId: owner }))
    expect(device.queued).toBe(false)
    let t = new Date()
    const tick = async (at: Date) => {
      clock = at
      // The hosts were heard from now: never lost by accident.
      for (const id of made.hosts) {
        if (hub.connected(id)) await db.update(cloudHosts).set({ lastSeenAt: at }).where(eq(cloudHosts.id, id))
      }
      return reconcileCloud(at, db, hub, scope)
    }
    await tick(t)
    const create = await one.next(`create`)
    expect(create).toMatchObject({ vmId: device.id, tier: `s`, imageVersion: version, deviceName: `Cloud S` })
    const createCmd = create as Extract<typeof create, { type: `create` }>
    expect(createCmd.diskKey).toMatch(/^[0-9a-f]{64}$/)
    expect(createCmd.installToken).toMatch(/^expi_/)
    await until(async () => (await deviceRow(device.id)).state === `running`)
    let row = await deviceRow(device.id)
    expect(row).toMatchObject({ hostId: h1, vmState: `running`, step: `signingIn`, queued: false })
    // The key is sealed in the vault, the token is the device's only one.
    expect(row.diskKeyCiphertext).toMatch(/^ev1\./)
    expect(openSecret(row.diskKeyCiphertext, cloudDiskKeySlot(device.id))).toBe(createCmd.diskKey)
    expect(await db.select().from(cliInstallTokens).where(eq(cliInstallTokens.cloudDeviceId, device.id))).toHaveLength(1)
    expect((await eventsOf(device.id)).map((e) => [e.kind, e.name, e.toState, e.handledAt !== null])).toEqual([
      [`action`, `create`, `creating`, true],
      [`system`, `booted`, `running`, true],
    ])

    // ── hours and egress from the host's meters (deltas) ─────────────
    one.vms.get(device.id)!.runningSeconds = 120
    one.vms.get(device.id)!.egressBytes = 1000
    one.meters()
    await until(async () => (await deviceRow(device.id)).activeSeconds === 120)
    one.vms.get(device.id)!.runningSeconds = 300
    one.meters()
    await until(async () => (await deviceRow(device.id)).activeSeconds === 300)
    expect((await deviceRow(device.id)).egressBytes).toBe(1000)

    // The guest registered: a devices row the sessions name.
    const steerId = `cloud-${id8()}`
    const [dev] = await db
      .insert(devices)
      .values({ userId: owner, deviceId: steerId, label: `Cloud S`, kind: `cloud` })
      .returning({ id: devices.id })
    await db.update(cloudDevices).set({ deviceRowId: dev!.id }).where(eq(cloudDevices.id, device.id))

    // ── idle: 10 minutes without a turn suspends it ──────────────────
    await db.update(cloudDevices).set({ lastActiveAt: t }).where(eq(cloudDevices.id, device.id))
    await tick(new Date(t.getTime() + 9 * MIN))
    expect((await deviceRow(device.id)).state).toBe(`running`)
    // sessionBusy: nothing busy on it.
    await until(() => one.busy.get(device.id) === false)
    t = new Date(t.getTime() + 10 * MIN)
    await tick(t)
    await one.next(`suspend`)
    await until(async () => (await deviceRow(device.id)).vmState === `suspended`)
    expect((await deviceRow(device.id)).state).toBe(`suspended`)
    expect((await eventsOf(device.id)).filter((e) => e.name === `idle`).at(-1)).toMatchObject({ kind: `system`, name: `idle`, fromState: `running`, toState: `suspended` })

    // ── a session send wakes it; the VM resumes with its key ─────────
    clock = t
    expect(await wakeCloudDeviceForSend(owner, steerId, t)).toBe(`woken`)
    expect((await deviceRow(device.id)).state).toBe(`running`)
    await tick(t)
    const resume = await one.next(`resume`)
    expect(resume).toMatchObject({ vmId: device.id, imageVersion: version, diskKey: createCmd.diskKey })
    await until(async () => (await deviceRow(device.id)).vmState === `running`)
    // A send to a running device: active, no event row per message.
    const before = (await eventsOf(device.id)).length
    expect(await wakeCloudDeviceForSend(owner, steerId, t)).toBe(`active`)
    expect((await eventsOf(device.id)).length).toBe(before)
    expect(await wakeCloudDeviceForSend(owner, `not-a-cloud-device`, t)).toBe(`none`)

    // The hours used up: a send is refused with the spec's copy.
    await db.update(cloudDevices).set({ activeSeconds: 60 * 3600 }).where(eq(cloudDevices.id, device.id))
    await expect(wakeCloudDeviceForSend(owner, steerId, t)).rejects.toMatchObject({
      code: `PRECONDITION_FAILED`,
      message: expect.stringMatching(/^Active hours used up · resets /),
    })
    await db.update(cloudDevices).set({ activeSeconds: 300 }).where(eq(cloudDevices.id, device.id))

    // ── a new period: the host's counters follow ─────────────────────
    const old = new Date(t.getTime() - 40 * 24 * 60 * MIN)
    await db.update(cloudDevices).set({ periodStart: old, hostPeriodStart: old, lastActiveAt: t }).where(eq(cloudDevices.id, device.id))
    await tick(t)
    await one.next(`newPeriod`)
    await until(async () => (await deviceRow(device.id)).hostPeriodStart?.getTime() === t.getTime())
    row = await deviceRow(device.id)
    expect(row).toMatchObject({ activeSeconds: 0, egressBytes: 0, meterSeconds: 0 })
    expect(row.periodStart.getTime()).toBe(t.getTime())

    // ── the nightly backup ────────────────────────────────────────────
    const night = new Date(Date.UTC(t.getUTCFullYear(), t.getUTCMonth(), t.getUTCDate() + 1, 3, 0, 0))
    await db.update(cloudDevices).set({ lastActiveAt: night }).where(eq(cloudDevices.id, device.id))
    await tick(night)
    expect(await one.next(`backup`)).toMatchObject({ vmId: device.id, diskKey: createCmd.diskKey })
    await until(async () => (await deviceRow(device.id)).lastBackupAt !== null)
    expect((await eventsOf(device.id)).filter((e) => e.name === `backup`).at(-1)).toMatchObject({ kind: `host`, name: `backup`, detail: expect.objectContaining({ keep: 7 }) })

    // ── the host is lost: suspended, the next wake restores elsewhere ─
    t = new Date(night.getTime() + 5 * MIN)
    clock = t
    one.close()
    await until(() => !hub.connected(h1))
    await db.update(cloudHosts).set({ lastSeenAt: new Date(t.getTime() - 4 * MIN) }).where(eq(cloudHosts.id, h1))
    await reconcileCloud(t, db, hub, scope)
    row = await deviceRow(device.id)
    expect(row).toMatchObject({ state: `suspended`, hostId: null, restorePending: true })
    expect((await eventsOf(device.id)).filter((e) => e.name === `hostLost`).at(-1)).toMatchObject({ kind: `system`, name: `hostLost`, toState: `suspended` })

    const two = new FakeHost(`test-${id8()}`)
    two.clock = () => clock.getTime()
    const h2 = await registerHost(two)
    cleanups.push(() => two.close())
    await two.connect(server.url)
    await until(() => hub.connected(h2))
    await db.update(cloudHosts).set({ lastSeenAt: t }).where(eq(cloudHosts.id, h2))
    expect(await wakeCloudDeviceForSend(owner, steerId, t)).toBe(`woken`)
    await reconcileCloud(t, db, hub, scope)
    expect(await two.next(`restoreBackup`)).toMatchObject({ vmId: device.id, tier: `s`, diskKey: createCmd.diskKey })
    await until(async () => (await deviceRow(device.id)).restorePending === false)
    expect(await deviceRow(device.id)).toMatchObject({ hostId: h2, vmState: `running`, state: `running` })

    // The old host comes back with its copy running: stopped, not deleted.
    one.vms.get(device.id)!.state = `running`
    await one.connect(server.url)
    expect(await one.next(`suspend`)).toMatchObject({ vmId: device.id })
    await until(() => one.vms.get(device.id)?.state === `suspended`)
    expect((await deviceRow(device.id)).hostId).toBe(h2)

    // ── the miner watchdog's audit ────────────────────────────────────
    two.send({ type: `audit`, events: [{ vmId: device.id, atMs: Date.now(), kind: `miner`, action: `suspended`, detail: `load 1000‰` }] })
    await until(async () => (await deviceRow(device.id)).state === `suspended`)
    expect((await deviceRow(device.id)).flags).toMatchObject({ miner: `suspended` })

    // ── delete: the host removes it (and its backups), the key goes ──
    await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `delete`, callerId: owner, id: device.id }))
    await tick(t)
    expect(await two.next(`delete`)).toMatchObject({ vmId: device.id })
    await until(async () => (await deviceRow(device.id)).diskKeyCiphertext === null)
    expect(await deviceRow(device.id)).toMatchObject({ state: `deleted`, hostId: null })
  })

  it(`a create with no connected host waits Queued`, async () => {
    await image()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `m`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const hub = new CloudHostHub(sqlHubStore(), { log: () => {} })
    const { device } = await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `create`, callerId: owner }))
    await reconcileCloud(new Date(), db, hub, { userIds: [owner] })
    const row = await deviceRow(device.id)
    expect(row.hostId).toBeNull()
    expect(row.state).toBe(`creating`)
  })

  it(`sessions.send to a suspended cloud device wakes it; with the hours used up it is refused`, async () => {
    await image()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const [team] = await db.insert(teams).values({ name: `Cloud`, slug: `cs-${id8()}` }).returning({ id: teams.id })
    made.teams.push(team!.id)
    await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
    const steerId = `cloud-${id8()}`
    const [dev] = await db
      .insert(devices)
      .values({ userId: owner, deviceId: steerId, label: `Cloud S`, kind: `cloud` })
      .returning({ id: devices.id })
    // A fresh host with room (the wake's capacity check), not connected here.
    const [host] = await db
      .insert(cloudHosts)
      .values({ name: `test-${id8()}`, publicKey: `ab`.repeat(32), capacity: { vcpu: 16, ramMb: 65536, diskGb: 1000 }, lastSeenAt: new Date() })
      .returning({ id: cloudHosts.id })
    made.hosts.push(host!.id)
    const [cd] = await db
      .insert(cloudDevices)
      .values({ userId: owner, tier: `s`, state: `suspended`, deviceRowId: dev!.id, hostId: host!.id, vmState: `suspended` })
      .returning({ id: cloudDevices.id })

    const sent = await sendSession({ userId: owner, input: { teamId: team!.id, deviceId: steerId, text: `hello` } })
    expect(sent.sessionId).toBeTruthy()
    expect((await deviceRow(cd!.id)).state).toBe(`running`)
    expect((await eventsOf(cd!.id)).map((e) => [e.kind, e.name, e.fromState, e.toState])).toEqual([[`action`, `wake`, `suspended`, `running`]])

    await db.update(cloudDevices).set({ state: `suspended`, activeSeconds: 60 * 3600 }).where(eq(cloudDevices.id, cd!.id))
    const count = async () => (await db.select({ id: sessions.id }).from(sessions).where(eq(sessions.teamId, team!.id))).length
    const before = await count()
    await expect(sendSession({ userId: owner, input: { teamId: team!.id, deviceId: steerId, text: `again` } })).rejects.toMatchObject({
      code: `PRECONDITION_FAILED`,
    })
    expect(await count()).toBe(before)
    expect((await deviceRow(cd!.id)).state).toBe(`suspended`)
  })
})
