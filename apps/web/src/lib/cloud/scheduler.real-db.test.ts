// @vitest-environment node
// #EXP-2366: the scheduler on the REAL migrated Postgres with fake hosts on
// a REAL WebSocket: a create placed and booted (the disk key sealed in the
// vault, a fresh install token), the hours from host meters, idle suspend,
// a session send's wake + resume, the refusal a send gets with the hours
// used up, a new period, the nightly backup, a lost host (its device
// restored from the backup on another host, the old copy stopped when it
// comes back), the miner audit and the delete; a restore that keeps failing
// (cloud-device.json `restoreCases`: backoff, then `failed`); and TWO web
// processes (two hubs, one database): a command queued by one reaches a
// host connected to the other, on its NOTIFY and on its tick, and two
// concurrent passes never double a command.
import { DEVICE_SIGNED_OUT } from "@exp/domain-contract/devices-list"
import cloudDeviceFixture from "@exp/domain-contract/fixtures/cloud-device.json" with { type: "json" }
import { afterAll, afterEach, describe, expect, it, vi } from "vitest"
import { and, eq, inArray, isNotNull, isNull, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import {
  cliInstallTokens,
  cloudDeviceEvents,
  cloudDevices,
  cloudEntitlements,
  cloudHostCommands,
  cloudHosts,
  cloudImages,
  devices,
  sessions,
  teamMembers,
  teams,
} from "@/db/schema"
import { filesOneAtATime, probeRealDb } from "@/test/real-db"
import { FakeHost, serveHub, TEST_SIGNER, until } from "@/test/cloud-fake-host"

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
if (ready.ok) filesOneAtATime(`cloud-hosts`)

const { CloudHostHub } = await import(`@/lib/cloud/hub`)
const { reconcileCloud, sqlHubStore } = await import(`@/lib/cloud/scheduler`)
const { runCloudAction, sqlCloudStore } = await import(`@/lib/cloud/devices`)
const { cloudDeviceRegistered } = await import(`@/lib/cloud/starter`)
const { claimInstallToken } = await import(`@/lib/auth/cli-install-token`)
const { wakeCloudDeviceForSend } = await import(`@/lib/cloud/wake`)
const { cloudDiskKeySlot, openSecret, sealSecret } = await import(`@/lib/emcp/vault`)
const { listenCommands } = await import(`@/lib/cloud/listen`)
const { sendSession } = await import(`@/lib/sessions/send`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { users: [] as string[], hosts: [] as string[], teams: [] as string[], image: null as string | null }
const cleanups: Array<() => Promise<void> | void> = []
const MIN = 60_000

// Each test's sockets and hubs go with it, and its hosts stop taking
// devices (`connected_to` is the database's: a later test would place there).
afterEach(async () => {
  for (const c of cleanups.splice(0)) await c()
  if (ready.ok && made.hosts.length) {
    await db.update(cloudHosts).set({ status: `disabled`, connectedTo: null }).where(inArray(cloudHosts.id, made.hosts))
  }
})

afterAll(async () => {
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

// The hub checks every host frame's stamp against ITS clock (within
// CLOCK_SKEW_MS), and the tests move that clock by minutes and hours: a
// result still on its way when the clock jumps is refused as stale and the
// socket closed (#EXP-2649: the next command never arrived). So the clock
// moves only once every command the hosts were sent is settled; a settled
// row is the whole result (the store applies it in one transaction).
async function settled(hostIds: readonly string[]): Promise<void> {
  if (hostIds.length === 0) return
  const open = async () =>
    (
      await db
        .select({ id: cloudHostCommands.id })
        .from(cloudHostCommands)
        .where(and(inArray(cloudHostCommands.hostId, [...hostIds]), isNotNull(cloudHostCommands.claimedBy), isNull(cloudHostCommands.handledAt)))
    ).length
  await until(async () => (await open()) === 0)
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
    const hub = new CloudHostHub(sqlHubStore(), { log: () => {}, now: () => clock, signer: TEST_SIGNER, tickMs: 0 })
    const server = await serveHub(hub)
    cleanups.push(() => server.close(), () => hub.stop())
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
      await settled(made.hosts.filter((id) => hub.connected(id)))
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
    // A host that lost its newest record in a power cut counts nothing twice.
    Object.assign(one.vms.get(device.id)!, { runningSeconds: 240, egressBytes: 900 })
    one.meters()
    Object.assign(one.vms.get(device.id)!, { runningSeconds: 310, egressBytes: 1100 })
    one.meters()
    await until(async () => (await deviceRow(device.id)).egressBytes === 1100)
    expect((await deviceRow(device.id)).activeSeconds).toBe(310)
    Object.assign(one.vms.get(device.id)!, { runningSeconds: 300, egressBytes: 1000 })
    await db.update(cloudDevices).set({ activeSeconds: 300, meterSeconds: 300, egressBytes: 1000, meterEgressBytes: 1000 }).where(eq(cloudDevices.id, device.id))

    // The guest signed in and registered: a devices row the sessions name.
    await db.update(cliInstallTokens).set({ usedAt: new Date() }).where(eq(cliInstallTokens.cloudDeviceId, device.id))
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

    // Signed out, nothing it is sent could arrive: refused, still suspended.
    await db.update(devices).set({ signedOut: true }).where(eq(devices.deviceId, steerId))
    await db.update(cloudDevices).set({ state: `suspended` }).where(eq(cloudDevices.id, device.id))
    await expect(wakeCloudDeviceForSend(owner, steerId, t)).rejects.toMatchObject({ code: `PRECONDITION_FAILED`, message: DEVICE_SIGNED_OUT.refused })
    expect((await deviceRow(device.id)).state).toBe(`suspended`)
    await db.update(devices).set({ signedOut: false }).where(eq(devices.deviceId, steerId))
    await db.update(cloudDevices).set({ state: `running` }).where(eq(cloudDevices.id, device.id))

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
    await db.update(cloudDevices).set({ lastActiveAt: night, firstUseAt: null, lastBackupAt: new Date(night.getTime() - 24 * 60 * MIN) }).where(eq(cloudDevices.id, device.id))
    await tick(night)
    expect(await one.next(`backup`)).toMatchObject({ vmId: device.id, diskKey: createCmd.diskKey })
    await until(async () => (await deviceRow(device.id)).lastBackupAt!.getTime() === night.getTime())
    // #EXP-2618: the backup time and its event row land together.
    expect((await eventsOf(device.id)).filter((e) => e.name === `backup`).at(-1)).toMatchObject({ kind: `host`, name: `backup`, detail: expect.objectContaining({ keep: 7 }) })

    // ── the host is lost: suspended, the next wake restores elsewhere ─
    await settled([h1])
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
    const hub = new CloudHostHub(sqlHubStore(), { log: () => {}, signer: TEST_SIGNER, tickMs: 0 })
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

  it(`a reset without an answer is sent again: the device keeps the key of the disk its host has`, async () => {
    const version = await image()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const scope = { userIds: [owner] }
    const hub = new CloudHostHub(sqlHubStore(), { log: () => {}, signer: TEST_SIGNER, tickMs: 0 })
    const server = await serveHub(hub)
    cleanups.push(() => server.close(), () => hub.stop())
    const host = new FakeHost(`test-${id8()}`)
    const h = await registerHost(host)
    cleanups.push(() => host.close())

    for (const action of [`reset`, `restart`] as const) {
      // A reset of a running device; a restart of one its host could never boot.
      const vmState = action === `reset` ? (`running` as const) : (`failed` as const)
      const old = `ab`.repeat(32)
      const [cd] = await db
        .insert(cloudDevices)
        .values({ userId: owner, tier: `s`, state: action === `reset` ? `running` : `failed`, imageVersion: version, hostId: h, vmState, step: action === `restart` ? `booting` : null, hostPeriodStart: new Date() })
        .returning({ id: cloudDevices.id })
      const id = cd!.id
      await db.update(cloudDevices).set({ diskKeyCiphertext: sealSecret(old, cloudDiskKeySlot(id)) }).where(eq(cloudDevices.id, id))
      host.vms.set(id, { state: vmState, runningSeconds: 0, egressBytes: 0, diskKey: old, backups: 1 })
      await host.connect(server.url)
      await until(() => hub.connected(h))

      host.autoAnswer = false
      await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action, callerId: owner, id }))
      await reconcileCloud(new Date(), db, hub, scope)
      const lost = await host.next(`reset`)
      // The connection ends before the host did anything: its disk stays.
      await host.close()
      await until(() => !hub.connected(h))
      await settled([h])
      expect(host.vms.get(id)!.diskKey).toBe(old)

      host.autoAnswer = true
      await host.connect(server.url)
      await until(() => hub.connected(h))
      await reconcileCloud(new Date(), db, hub, scope)
      const again = await host.next(`reset`)
      expect(again.cmdId).not.toBe(lost.cmdId)
      await until(async () => (await deviceRow(id)).vmState === `running`)
      await settled([h])
      const row = await deviceRow(id)
      expect(row.state).toBe(`running`)
      expect(openSecret(row.diskKeyCiphertext, cloudDiskKeySlot(id))).toBe(host.vms.get(id)!.diskKey)
      expect(host.vms.get(id)!.diskKey).not.toBe(old)

      // Answered: never a third time.
      await reconcileCloud(new Date(), db, hub, scope)
      await settled([h])
      expect(host.received.filter((c) => c.type === `reset`)).toEqual([])
      await host.close()
      await until(() => !hub.connected(h))
      await db.delete(cloudDevices).where(eq(cloudDevices.id, id))
      host.vms.delete(id)
    }
  })

  it(`a failed restore without an answer keeps the backup: it is tried again, and a restart restores`, async () => {
    const version = await image()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const scope = { userIds: [owner] }
    const hub = new CloudHostHub(sqlHubStore(), { log: () => {}, signer: TEST_SIGNER, tickMs: 0 })
    const server = await serveHub(hub)
    cleanups.push(() => server.close(), () => hub.stop())
    const host = new FakeHost(`test-${id8()}`)
    const h = await registerHost(host)
    cleanups.push(() => host.close())
    await host.connect(server.url)
    await until(() => hub.connected(h))
    const [cd] = await db
      .insert(cloudDevices)
      .values({ userId: owner, tier: `s`, state: `running`, imageVersion: version, restorePending: true, lastBackupAt: new Date(Date.now() - 60 * MIN) })
      .returning({ id: cloudDevices.id })
    const id = cd!.id
    const key = `cd`.repeat(32)
    await db.update(cloudDevices).set({ diskKeyCiphertext: sealSecret(key, cloudDiskKeySlot(id)) }).where(eq(cloudDevices.id, id))

    host.autoAnswer = false
    await reconcileCloud(new Date(), db, hub, scope)
    expect(await host.next(`restoreBackup`)).toMatchObject({ vmId: id })
    // It failed on the host while the connection was gone.
    host.close()
    await until(async () => !hub.connected(h))
    await settled([h])
    host.vms.set(id, { state: `failed`, runningSeconds: 0, egressBytes: 0, diskKey: key, backups: 1 })
    host.autoAnswer = true
    await host.connect(server.url)
    await until(() => hub.connected(h))
    await until(async () => (await deviceRow(id)).vmState === `failed`)

    await reconcileCloud(new Date(), db, hub, scope)
    const row = await deviceRow(id)
    expect(row).toMatchObject({ state: `running`, hostId: null, vmState: null, restorePending: true, restoreFailures: 1 })
    expect(row.retryAt!.getTime()).toBeGreaterThan(Date.now())
    expect((await eventsOf(id)).map((e) => e.name)).toEqual([`restoreBackupFailed`])

    // The person does not wait for the backoff.
    await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `restart`, callerId: owner, id }))
    await reconcileCloud(new Date(), db, hub, scope)
    expect(await host.next(`restoreBackup`)).toMatchObject({ vmId: id, diskKey: key })
    await until(async () => (await deviceRow(id)).restorePending === false)
    expect(await deviceRow(id)).toMatchObject({ state: `running`, hostId: h, vmState: `running`, restoreFailures: 0, retryAt: null })
    expect(host.received.filter((c) => c.type === `reset`)).toEqual([])
  })

  it(`a host that reconnects while its old connection is still closing stays connected`, async () => {
    // The old connection's last write (`connected_to` cleared) is held back.
    let release = () => {}
    const gate = new Promise<void>((r) => (release = r))
    let clearing = false
    let cleared = false
    const slow = new Proxy(db, {
      get(target, prop) {
        const value = Reflect.get(target, prop) as unknown
        if (prop !== `update`) return typeof value === `function` ? value.bind(target) : value
        return (table: typeof cloudHosts) => ({
          set: (values: Partial<typeof cloudHosts.$inferInsert>) => {
            const query = target.update(table).set(values)
            if ((table as unknown) !== cloudHosts || values.connectedTo !== null) return query
            return {
              where: async (cond: ReturnType<typeof eq>) => {
                clearing = true
                await gate
                await query.where(cond)
                cleared = true
              },
            }
          },
        })
      },
    })
    const hub = new CloudHostHub(sqlHubStore(slow), { log: () => {}, signer: TEST_SIGNER, tickMs: 0 })
    const server = await serveHub(hub)
    cleanups.push(() => server.close(), () => hub.stop())
    const host = new FakeHost(`test-${id8()}`)
    const h = await registerHost(host)
    cleanups.push(() => host.close(), () => release())
    await host.connect(server.url)
    await until(() => hub.connected(h))

    host.close()
    await until(() => clearing)
    await host.connect(server.url)
    // Time for the new hello to overtake the old write, if it could.
    await new Promise((r) => setTimeout(r, 200))
    release()
    await until(() => cleared && hub.connected(h))
    expect((await db.select().from(cloudHosts).where(eq(cloudHosts.id, h)))[0]!.connectedTo).toBe(hub.processId)
  })

  it(`a mark cleared by another process's late goodbye comes back with the next meters`, async () => {
    const store = sqlHubStore()
    const hub = new CloudHostHub(store, { log: () => {}, signer: TEST_SIGNER, tickMs: 0 })
    const server = await serveHub(hub)
    cleanups.push(() => server.close(), () => hub.stop())
    const host = new FakeHost(`test-${id8()}`)
    const h = await registerHost(host)
    cleanups.push(() => host.close())
    const mark = async () => (await db.select().from(cloudHosts).where(eq(cloudHosts.id, h)))[0]!.connectedTo
    await host.connect(server.url)
    await until(() => hub.connected(h))

    // The other process writes a hello whose socket is already gone.
    const hello = {
      type: `hello` as const,
      hostId: host.name,
      protocol: 2,
      version: `0.1.0`,
      publicKey: host.publicKeyHex,
      nonce: `0`.repeat(64),
      capacity: { vcpu: 16, ramMb: 65536, diskGb: 1000 },
      vms: [],
    }
    await store.hello(h, hello, new Date(), `elsewhere`)
    // Held by another process: meters here do not take it.
    host.meters()
    host.send({ type: `audit`, events: [] })
    await new Promise((r) => setTimeout(r, 100))
    expect(await mark()).toBe(`elsewhere`)
    await store.disconnect(h, `elsewhere`, new Date())
    expect(await mark()).toBeNull()
    host.meters()
    await until(async () => (await mark()) === hub.processId)
  })

  it(`a reset that ran, its answer lost, is not sent again once the new guest signed in`, async () => {
    const version = await image()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const scope = { userIds: [owner] }
    const store = sqlHubStore()
    const hub = new CloudHostHub(store, { log: () => {}, signer: TEST_SIGNER, tickMs: 0 })
    const server = await serveHub(hub)
    cleanups.push(() => server.close(), () => hub.stop())
    const host = new FakeHost(`test-${id8()}`)
    const h = await registerHost(host)
    cleanups.push(() => host.close())

    // The guest signs in before the next pass, or after it planned the reset.
    for (const when of [`before the pass`, `before the claim`] as const) {
      const old = `ab`.repeat(32)
      const [cd] = await db
        .insert(cloudDevices)
        .values({ userId: owner, tier: `s`, state: `running`, imageVersion: version, hostId: h, vmState: `running`, hostPeriodStart: new Date() })
        .returning({ id: cloudDevices.id })
      const id = cd!.id
      await db.update(cloudDevices).set({ diskKeyCiphertext: sealSecret(old, cloudDiskKeySlot(id)) }).where(eq(cloudDevices.id, id))
      host.vms.set(id, { state: `running`, runningSeconds: 0, egressBytes: 0, diskKey: old, backups: 1 })
      await host.connect(server.url)
      await until(() => hub.connected(h))
      host.autoAnswer = false
      await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `reset`, callerId: owner, id }))
      const guest = { rowId: crypto.randomUUID(), deviceId: `vm-${id8()}` }
      // The old guest registers once more: nothing booted anew yet.
      await cloudDeviceRegistered(db, id, guest)
      expect((await deviceRow(id)).step).toBe(`reserving`)
      await reconcileCloud(new Date(), db, hub, scope)
      const cmd = await host.next(`reset`)
      if (cmd.type !== `reset`) throw new Error(cmd.type)
      host.close()
      await until(() => !hub.connected(h))
      await settled([h])
      // It ran on the host all the same, and the new guest signs in.
      host.vms.set(id, { state: `running`, runningSeconds: 0, egressBytes: 0, diskKey: cmd.diskKey, backups: 0 })
      const signIn = async () => {
        expect(await claimInstallToken(db, cmd.installToken)).toEqual({ userId: owner, cloudDeviceId: id, signedInWith: null })
        await cloudDeviceRegistered(db, id, guest)
      }
      const request = (await eventsOf(id)).find((e) => e.name === `reset`)!
      expect(request.handledAt).toBeNull()
      await signIn()
      if (when === `before the claim`) {
        await store.enqueue([{ hostId: h, deviceId: id, type: `reset`, meta: { eventId: request.id } }], new Date())
        expect(await store.claim([h], `elsewhere`, new Date())).toEqual([])
        expect((await eventsOf(id)).find((e) => e.id === request.id)!.handledAt).not.toBeNull()
      }

      host.autoAnswer = true
      await host.connect(server.url)
      await until(() => hub.connected(h))
      await reconcileCloud(new Date(), db, hub, scope)
      await settled([h])
      expect(host.received.filter((c) => c.type === `reset`)).toEqual([])
      const row = await deviceRow(id)
      expect(row).toMatchObject({ state: `running`, vmState: `running`, step: null })
      expect(openSecret(row.diskKeyCiphertext, cloudDiskKeySlot(id))).toBe(cmd.diskKey)
      host.close()
      await until(() => !hub.connected(h))
      await db.delete(cloudDevices).where(eq(cloudDevices.id, id))
      host.vms.delete(id)
    }
  })

  it(`a restore that keeps failing backs off 10 min, 30 min, 2 h, then the device fails`, async () => {
    const version = await image()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const scope = { userIds: [owner] }
    let clock = new Date()
    const hub = new CloudHostHub(sqlHubStore(), { log: () => {}, now: () => clock, signer: TEST_SIGNER, tickMs: 0 })
    const server = await serveHub(hub)
    cleanups.push(() => server.close(), () => hub.stop())
    const host = new FakeHost(`test-${id8()}`)
    host.clock = () => clock.getTime()
    const h = await registerHost(host)
    cleanups.push(() => host.close())
    await host.connect(server.url)
    await until(() => hub.connected(h))

    // A host-lost device a send woke: running, nowhere, a backup to restore.
    const key = `cd`.repeat(32)
    const [cd] = await db
      .insert(cloudDevices)
      .values({ userId: owner, tier: `s`, state: `running`, imageVersion: version, restorePending: true, lastBackupAt: new Date(clock.getTime() - 60 * MIN) })
      .returning({ id: cloudDevices.id })
    const id = cd!.id
    await db.update(cloudDevices).set({ diskKeyCiphertext: sealSecret(key, cloudDiskKeySlot(id)) }).where(eq(cloudDevices.id, id))
    const errors = vi.spyOn(console, `error`).mockImplementation(() => {})
    cleanups.push(() => errors.mockRestore())

    const tick = async (at: Date) => {
      await settled([h])
      clock = at
      await db.update(cloudHosts).set({ lastSeenAt: at }).where(eq(cloudHosts.id, h))
      return reconcileCloud(at, db, hub, scope)
    }
    const restores = () => host.received.filter((c) => c.type === `restoreBackup`).length
    let t = clock
    for (const c of cloudDeviceFixture.restoreCases.filter((x) => x.failures <= 4)) {
      const before = restores()
      host.autoAnswer = false
      await tick(t)
      const cmd = await host.next(`restoreBackup`)
      expect(cmd).toMatchObject({ vmId: id, diskKey: key })
      // Another process's pass took the host's older copy for the restored
      // one meanwhile: the failure still leaves the restore to do.
      await db.update(cloudDevices).set({ restorePending: false }).where(eq(cloudDevices.id, id))
      host.autoAnswer = true
      host.failNext.restoreBackup = `restic: repository unreachable`
      host.answer(cmd)
      for (const busy of host.received.filter((x) => x.type === `sessionBusy`)) host.answer(busy)
      // The failure lands in ONE transaction: the count is seen with its
      // backoff (or the failed state), never before it.
      await until(async () => (await deviceRow(id)).restoreFailures === c.failures)
      const row = await deviceRow(id)
      expect(row).toMatchObject({ hostId: null, vmState: null, restorePending: true })
      if (c.expected.verdict === `retry`) {
        const after = c.expected.afterMinutes! * MIN
        expect(row.state).toBe(`running`)
        expect(row.retryAt?.getTime()).toBe(t.getTime() + after)
        // Nothing before the backoff is over.
        await tick(new Date(t.getTime() + after - MIN))
        expect(restores()).toBe(before)
        t = new Date(t.getTime() + after)
      } else {
        expect(row.state).toBe(`failed`)
        // One result, one transaction: the host's row, then the state's, in
        // the order written.
        expect((await eventsOf(id)).slice(-2).map((e) => [e.kind, e.name, e.fromState, e.toState])).toEqual([
          [`host`, `restoreBackupFailed`, null, null],
          [`system`, `restoreFailed`, `running`, `failed`],
        ])
        expect(errors).toHaveBeenCalledWith(expect.stringMatching(/restore failed 4 times/))
      }
    }
    // Failed stays failed: no more tries.
    await tick(new Date(t.getTime() + 24 * 60 * MIN))
    expect(host.received.filter((c) => c.type === `restoreBackup`)).toEqual([])

    // The owner's restart starts the count over; this restore boots.
    t = new Date(t.getTime() + 24 * 60 * MIN)
    clock = t
    await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `restart`, callerId: owner, id }))
    await tick(t)
    expect(await host.next(`restoreBackup`)).toMatchObject({ vmId: id })
    await until(async () => (await deviceRow(id)).restorePending === false)
    expect(await deviceRow(id)).toMatchObject({ state: `running`, hostId: h, vmState: `running`, restoreFailures: 0, retryAt: null })
  })

  it(`two web processes: a command queued by one reaches a host on the other (NOTIFY, then the tick)`, async () => {
    await image()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const scope = { userIds: [owner] }

    // Process A: no host of its own. Process B: the host's socket, the
    // NOTIFY listener, no tick (so only the NOTIFY can deliver).
    const a = new CloudHostHub(sqlHubStore(), { log: () => {}, signer: TEST_SIGNER, tickMs: 0, processId: `proc-a-${id8()}` })
    const b = new CloudHostHub(sqlHubStore(), {
      log: () => {},
      signer: TEST_SIGNER,
      tickMs: 0,
      processId: `proc-b-${id8()}`,
      listen: (onHost) => listenCommands(onHost, { log: () => {} }),
    })
    const serverA = await serveHub(a)
    const serverB = await serveHub(b)
    cleanups.push(() => serverA.close(), () => serverB.close(), () => a.stop(), () => b.stop())
    const host = new FakeHost(`test-${id8()}`)
    const h = await registerHost(host)
    cleanups.push(() => host.close())
    await host.connect(serverB.url)
    await until(async () => (await db.select().from(cloudHosts).where(eq(cloudHosts.id, h)))[0]!.connectedTo === b.processId)
    expect(a.connected(h)).toBe(false)
    // Let the listener's LISTEN land.
    await new Promise((r) => setTimeout(r, 300))

    // ── A's pass places the device on B's host and queues the create ──
    const { device } = await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `create`, callerId: owner }))
    const t = new Date()
    await db.update(cloudHosts).set({ lastSeenAt: t }).where(eq(cloudHosts.id, h))
    await reconcileCloud(t, db, a, scope)
    expect(await host.next(`create`, 5000)).toMatchObject({ vmId: device.id })
    expect(host.refused).toEqual([])
    await until(async () => (await deviceRow(device.id)).state === `running`)
    const [create] = await db
      .select()
      .from(cloudHostCommands)
      .where(and(eq(cloudHostCommands.deviceId, device.id), eq(cloudHostCommands.type, `create`)))
    expect(create).toMatchObject({ hostId: h, claimedBy: b.processId, ok: true, error: null })
    expect(create!.handledAt).not.toBeNull()

    // ── without the listener the tick claims ──────────────────────────
    const c = new CloudHostHub(sqlHubStore(), { log: () => {}, signer: TEST_SIGNER, tickMs: 50, processId: `proc-c-${id8()}` })
    const serverC = await serveHub(c)
    cleanups.push(() => serverC.close(), () => c.stop())
    host.close()
    await until(() => !b.connected(h))
    await host.connect(serverC.url)
    await until(async () => (await db.select().from(cloudHosts).where(eq(cloudHosts.id, h)))[0]!.connectedTo === c.processId)
    // Idle: eleven minutes later, nothing busy.
    const later = new Date(t.getTime() + 11 * MIN)
    await db.update(cloudHosts).set({ lastSeenAt: later }).where(eq(cloudHosts.id, h))
    await reconcileCloud(later, db, a, scope)
    expect(await host.next(`suspend`, 5000)).toMatchObject({ vmId: device.id })
    await until(async () => (await deviceRow(device.id)).vmState === `suspended`)
    expect(host.refused).toEqual([])
  })

  it(`two processes' passes at once queue one command, not two`, async () => {
    await image()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 60_000) })
    const scope = { userIds: [owner] }
    // A host connected to a third process (nobody claims here).
    const [host] = await db
      .insert(cloudHosts)
      .values({
        name: `test-${id8()}`,
        publicKey: `ab`.repeat(32),
        capacity: { vcpu: 16, ramMb: 65536, diskGb: 1000 },
        lastSeenAt: new Date(),
        connectedTo: `elsewhere`,
      })
      .returning({ id: cloudHosts.id })
    made.hosts.push(host!.id)
    const a = new CloudHostHub(sqlHubStore(), { log: () => {}, signer: TEST_SIGNER, tickMs: 0 })
    const b = new CloudHostHub(sqlHubStore(), { log: () => {}, signer: TEST_SIGNER, tickMs: 0 })
    const { device } = await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `create`, callerId: owner }))
    const t = new Date()
    await Promise.all([reconcileCloud(t, db, a, scope), reconcileCloud(t, db, b, scope)])
    const rows = await db
      .select()
      .from(cloudHostCommands)
      .where(and(eq(cloudHostCommands.deviceId, device.id), eq(cloudHostCommands.type, `create`)))
    expect(rows).toHaveLength(1)
    expect((await deviceRow(device.id)).hostId).toBe(host!.id)
    // Nobody claimed it: dropped after a while, and the level rule asks again.
    const later = new Date(t.getTime() + 2.5 * MIN)
    await db.update(cloudHosts).set({ lastSeenAt: later }).where(eq(cloudHosts.id, host!.id))
    await reconcileCloud(later, db, a, scope)
    const after = await db.select().from(cloudHostCommands).where(eq(cloudHostCommands.deviceId, device.id)).orderBy(cloudHostCommands.createdAt)
    expect(after.filter((r) => r.type === `create`).map((r) => r.error)).toEqual([`unclaimed`, null])
  })
})
