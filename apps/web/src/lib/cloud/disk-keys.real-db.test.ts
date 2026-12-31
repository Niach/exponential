// @vitest-environment node
// A disk key is never dropped or replaced while a disk or a backup may still
// need it (disk-keys.ts), on the REAL migrated Postgres with fake hosts on a
// REAL WebSocket: a vault key that doesn't open the stored ones (no row
// changes, an alert, and it goes on once the right one is back), a host lost
// before the first backup, a reset that ran, failed, or never got through,
// the first backup soon after the first use, and the check at start.
import { randomBytes } from "node:crypto"
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from "vitest"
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
  cloudRetiredDiskKeys,
  devices,
} from "@/db/schema"
import { filesOneAtATime, probeRealDb } from "@/test/real-db"
import { FakeHost, serveHub, TEST_SIGNER, until } from "@/test/cloud-fake-host"

const alerts = vi.hoisted(() => [] as Array<{ message: string; extra?: Record<string, unknown> }>)
vi.mock(`@sentry/core`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@sentry/core")>()),
  captureMessage: (message: string, context?: { extra?: Record<string, unknown> }) => {
    alerts.push({ message, extra: context?.extra })
    return ``
  },
}))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'cloud_retired_disk_keys') AS ok
`)
if (!ready.ok) console.info(`[cloud disk-keys.real-db] skipped: ${ready.reason}`)
if (ready.ok) filesOneAtATime(`cloud-hosts`)

const { CloudHostHub } = await import(`@/lib/cloud/hub`)
const { reconcileCloud, sqlHubStore } = await import(`@/lib/cloud/scheduler`)
const { assertDiskKeyVault, checkDiskKeys, openDiskKey } = await import(`@/lib/cloud/disk-keys`)
const { runCloudAction, sqlCloudStore } = await import(`@/lib/cloud/devices`)
const { wakeCloudDeviceForSend } = await import(`@/lib/cloud/wake`)
const { sweepRetiredDiskKeys } = await import(`@/lib/emcp/vault-sweep`)
const { cloudDiskKeySlot, isSealed, sealSecret, needsReseal } = await import(`@/lib/emcp/vault`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const MIN = 60_000
const OLD = `ab`.repeat(32)
const vaultKey = (kid: string) => `${kid}:${randomBytes(32).toString(`base64`)}`
const RIGHT = vaultKey(`right`)
const made = { users: [] as string[], hosts: [] as string[], image: null as string | null }
const cleanups: Array<() => Promise<unknown> | unknown> = []
const env = { VAULT_KEY: process.env.VAULT_KEY, VAULT_KEYS_RETIRED: process.env.VAULT_KEYS_RETIRED, BETTER_AUTH_SECRET: process.env.BETTER_AUTH_SECRET }
const setVault = (key: string | undefined) => {
  if (key === undefined) delete process.env.VAULT_KEY
  else process.env.VAULT_KEY = key
}

beforeEach(() => {
  setVault(RIGHT)
  delete process.env.VAULT_KEYS_RETIRED
  process.env.BETTER_AUTH_SECRET = `disk-keys-test-secret-aaaaaaaaaaaaaaaa`
  alerts.length = 0
  const errors = vi.spyOn(console, `error`).mockImplementation(() => {})
  cleanups.push(() => errors.mockRestore())
})

afterEach(async () => {
  for (const c of cleanups.splice(0)) await c()
  if (ready.ok && made.hosts.length) {
    await db.delete(cloudDevices).where(inArray(cloudDevices.userId, made.users))
    await db.update(cloudHosts).set({ status: `disabled`, connectedTo: null }).where(inArray(cloudHosts.id, made.hosts))
  }
})

afterAll(async () => {
  for (const [name, value] of Object.entries(env)) {
    if (value === undefined) delete process.env[name]
    else process.env[name] = value
  }
  if (!ready.ok) return
  const list = (ids: string[]) => sql.raw(`('${ids.join(`','`)}')`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${list(made.users)}`)
  if (made.hosts.length) await db.execute(sql`DELETE FROM cloud_hosts WHERE id IN ${list(made.hosts)}`)
  if (made.image) await db.delete(cloudImages).where(eq(cloudImages.id, made.image))
})

async function user(): Promise<string> {
  const id = `diskkeys-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@cloud.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function image(): Promise<string> {
  const [existing] = await db
    .select({ version: cloudImages.version })
    .from(cloudImages)
    .where(and(eq(cloudImages.isDefault, true), isNull(cloudImages.retiredAt)))
  if (existing) return existing.version
  const version = `test-${id8()}`
  const [row] = await db
    .insert(cloudImages)
    .values({ version, kernelSha256: `0`.repeat(64), rootfsSha256: `0`.repeat(64), isDefault: true })
    .returning({ id: cloudImages.id })
  made.image = row!.id
  return version
}

/** A hub and one clock for it and its hosts. */
async function fleet() {
  let clock = new Date()
  const hub = new CloudHostHub(sqlHubStore(), { log: () => {}, now: () => clock, signer: TEST_SIGNER, tickMs: 0 })
  const server = await serveHub(hub)
  const hostIds: string[] = []
  cleanups.push(() => server.close(), () => hub.stop())
  const settled = () =>
    until(async () => {
      const open = await db
        .select({ id: cloudHostCommands.id })
        .from(cloudHostCommands)
        .where(and(inArray(cloudHostCommands.hostId, hostIds), isNotNull(cloudHostCommands.claimedBy), isNull(cloudHostCommands.handledAt)))
      return open.length === 0
    })
  return {
    hub,
    url: server.url,
    settled,
    async host() {
      const fake = new FakeHost(`test-${id8()}`)
      fake.clock = () => clock.getTime()
      const [row] = await db.insert(cloudHosts).values({ name: fake.name, publicKey: fake.publicKeyHex }).returning({ id: cloudHosts.id })
      made.hosts.push(row!.id)
      hostIds.push(row!.id)
      cleanups.push(() => fake.close())
      await fake.connect(server.url)
      await until(() => hub.connected(row!.id))
      return { fake, id: row!.id }
    },
    /** One pass at `at`: connected hosts were heard from just now. */
    async tick(userIds: string[], at: Date = clock) {
      if (hostIds.some((id) => hub.connected(id))) await settled()
      clock = at
      for (const id of hostIds) if (hub.connected(id)) await db.update(cloudHosts).set({ lastSeenAt: at }).where(eq(cloudHosts.id, id))
      return reconcileCloud(at, db, hub, { userIds })
    },
    now: () => clock,
    /** The host goes away and counts as lost. */
    async lose(host: { fake: FakeHost; id: string }) {
      host.fake.close()
      await until(() => !hub.connected(host.id))
      await until(async () => (await db.select().from(cloudHosts).where(eq(cloudHosts.id, host.id)))[0]!.connectedTo === null)
      await db.update(cloudHosts).set({ lastSeenAt: new Date(clock.getTime() - 10 * MIN) }).where(eq(cloudHosts.id, host.id))
    },
  }
}

async function device(userId: string, over: Partial<typeof cloudDevices.$inferInsert>, key: string | null = OLD): Promise<string> {
  const [row] = await db
    .insert(cloudDevices)
    .values({ userId, tier: `s`, state: `running`, imageVersion: await image(), hostPeriodStart: new Date(), lastActiveAt: new Date(), ...over })
    .returning({ id: cloudDevices.id })
  const id = row!.id
  if (key) await db.update(cloudDevices).set({ diskKeyCiphertext: sealSecret(key, cloudDiskKeySlot(id)) }).where(eq(cloudDevices.id, id))
  return id
}

const deviceRow = async (id: string) => (await db.select().from(cloudDevices).where(eq(cloudDevices.id, id)))[0]!
const retired = async (id: string) => db.select().from(cloudRetiredDiskKeys).where(eq(cloudRetiredDiskKeys.deviceId, id))
const request = async (id: string, name: string) =>
  (await db.insert(cloudDeviceEvents).values({ cloudDeviceId: id, kind: `action`, name }).returning({ id: cloudDeviceEvents.id }))[0]!.id
/** Every key the server can still open for the device. */
async function openable(id: string): Promise<string[]> {
  const all = [(await deviceRow(id)).diskKeyCiphertext, ...(await retired(id)).map((r) => r.ciphertext)]
  return all.flatMap((sealed) => {
    const key = openDiskKey(sealed, id)
    return key.kind === `ok` ? [key.key] : []
  })
}
const current = async (id: string) => {
  const key = openDiskKey((await deviceRow(id)).diskKeyCiphertext, id)
  return key.kind === `ok` ? key.key : key.kind
}
const vm = (diskKey: string, state: `running` | `suspended` = `running`, backups = 1) => ({ state, runningSeconds: 0, egressBytes: 0, diskKey, backups })

describe.skipIf(!ready.ok)(`disk keys on the real database`, () => {
  it(`a vault key that opens none of them changes no row and raises an alert; the right one goes on`, async () => {
    const f = await fleet()
    const host = await f.host()
    const people = [await user(), await user(), await user(), await user(), await user()]
    const backup = new Date(Date.now() - 60 * MIN)
    const restoring = await device(people[0]!, { restorePending: true, lastBackupAt: backup })
    const creating = await device(people[1]!, { state: `creating`, step: `reserving` })
    const waking = await device(people[2]!, { hostId: host.id, vmState: `suspended`, lastBackupAt: backup })
    const resetting = await device(people[3]!, { state: `resetting`, hostId: host.id, vmState: `running`, lastBackupAt: backup })
    const brandNew = await device(people[4]!, { state: `creating`, step: `reserving` }, null)
    host.fake.vms.set(waking, vm(OLD, `suspended`))
    host.fake.vms.set(resetting, vm(OLD))
    const wish = await request(resetting, `reset`)
    const known = [restoring, creating, waking, resetting]
    const rows = () =>
      db
        .select()
        .from(cloudDevices)
        .where(inArray(cloudDevices.id, known))
        .orderBy(cloudDevices.id)
        .then((all) => all.map(({ busySent: _busySent, updatedAt: _updatedAt, ...row }) => row))
    const before = await rows()

    setVault(vaultKey(`wrong`))
    await f.tick(people)
    await f.tick(people)
    await f.settled()
    expect(await rows()).toEqual(before)
    expect(host.fake.received.filter((c) => c.type !== `sessionBusy`)).toEqual([])
    expect((await db.select().from(cloudDeviceEvents).where(eq(cloudDeviceEvents.id, wish)))[0]!.handledAt).toBeNull()
    // Once per device, not with every pass.
    for (const id of known) expect(alerts.filter((a) => a.extra?.deviceId === id)).toEqual([expect.objectContaining({ message: expect.stringMatching(/does not open/) })])
    // Nothing new is sealed under it either.
    expect((await deviceRow(brandNew)).diskKeyCiphertext).toBeNull()
    expect(alerts.some((a) => /no new one is made/.test(a.message))).toBe(true)
    // Asked once, not with every pass.
    const asked = async () => (await db.select().from(cloudHostCommands).where(and(eq(cloudHostCommands.deviceId, brandNew), eq(cloudHostCommands.type, `create`)))).length
    expect(await asked()).toBe(1)

    setVault(RIGHT)
    await f.tick(people)
    expect(await host.fake.next(`restoreBackup`)).toMatchObject({ vmId: restoring, diskKey: OLD })
    expect(await host.fake.next(`resume`)).toMatchObject({ vmId: waking, diskKey: OLD })
    await until(async () => (await deviceRow(restoring)).restorePending === false)
    await f.settled()
    const creates = host.fake.received.filter((c) => c.type === `create`)
    expect(creates.find((c) => c.vmId === creating)).toMatchObject({ diskKey: OLD })
  })

  it(`the process that sends a command can't open the key: the command is dropped, nothing changes`, async () => {
    const f = await fleet()
    const host = await f.host()
    const store = sqlHubStore()
    for (const type of [`create`, `reset`, `resume`, `backup`, `restoreBackup`] as const) {
      const id = await device(await user(), { hostId: host.id, vmState: `suspended`, lastBackupAt: new Date() })
      const { updatedAt: _u, ...before } = await deviceRow(id)
      alerts.length = 0
      setVault(vaultKey(`wrong`))
      await store.enqueue([{ hostId: host.id, deviceId: id, type }], new Date())
      expect(await store.claim([host.id], `elsewhere`, new Date())).toEqual([])
      const { updatedAt: _v, ...after } = await deviceRow(id)
      expect(after).toEqual(before)
      expect(await retired(id)).toEqual([])
      expect(alerts).toEqual([expect.objectContaining({ extra: { deviceId: id } })])
      setVault(RIGHT)
      expect(await openable(id)).toEqual([OLD])
    }
  })

  it(`a host lost before the first backup: the device starts empty, the old disk still opens`, async () => {
    const f = await fleet()
    const one = await f.host()
    const owner = await user()
    const id = await device(owner, { hostId: one.id, vmState: `running`, lastBackupAt: null })
    one.fake.vms.set(id, vm(OLD, `running`, 0))
    await f.lose(one)
    await f.tick([owner])
    expect(await deviceRow(id)).toMatchObject({ state: `suspended`, hostId: null, restorePending: true })
    const two = await f.host()
    await db.update(cloudDevices).set({ state: `running` }).where(eq(cloudDevices.id, id))
    await f.tick([owner])
    expect(await two.fake.next(`create`)).toMatchObject({ vmId: id })
    await until(async () => (await deviceRow(id)).state === `running`)
    expect(await deviceRow(id)).toMatchObject({ hostId: two.id, restorePending: false, lastBackupAt: null })
    expect(await openable(id)).toContain(one.fake.vms.get(id)!.diskKey)
    expect(await openable(id)).toContain(two.fake.vms.get(id)!.diskKey)
    expect(alerts.filter((a) => /started empty/.test(a.message) && a.extra?.deviceId === id)).toHaveLength(1)

    // Their reset replaces it here; the copy on the lost host still opens.
    await db.update(cloudDevices).set({ state: `resetting` }).where(eq(cloudDevices.id, id))
    await request(id, `reset`)
    await f.tick([owner])
    await two.fake.next(`reset`)
    await until(async () => (await deviceRow(id)).state === `running`)
    expect(await current(id)).toBe(two.fake.vms.get(id)!.diskKey)
    expect(await openable(id)).toContain(OLD)
  })

  it(`a reset of a device whose host was lost keeps the key of the old disk and the backups`, async () => {
    const f = await fleet()
    const host = await f.host()
    const owner = await user()
    const id = await device(owner, { state: `resetting`, restorePending: true, lastBackupAt: new Date() })
    await request(id, `reset`)
    await f.tick([owner])
    expect(await host.fake.next(`create`)).toMatchObject({ vmId: id })
    await until(async () => (await deviceRow(id)).state === `running`)
    expect(await deviceRow(id)).toMatchObject({ restorePending: false, lastBackupAt: null })
    expect(await openable(id)).toContain(OLD)
  })

  it(`a reset keeps the old key until the host confirmed it`, async () => {
    const f = await fleet()
    const host = await f.host()
    const owner = await user()
    const id = await device(owner, { state: `resetting`, hostId: host.id, vmState: `running`, lastBackupAt: new Date() })
    host.fake.vms.set(id, vm(OLD))
    await host.fake.connect(f.url)
    await until(() => f.hub.connected(host.id))
    await request(id, `reset`)

    // Sent, and the connection ends: the disk on the host is the old one.
    host.fake.autoAnswer = false
    await f.tick([owner])
    await host.fake.next(`reset`)
    host.fake.close()
    await until(() => !f.hub.connected(host.id))
    await f.settled()
    expect(host.fake.vms.get(id)!.diskKey).toBe(OLD)
    expect(await openable(id)).toContain(OLD)

    // Refused by the host: the old disk may be there, or not.
    host.fake.failNext.reset = `wipe backups: connection refused`
    host.fake.autoAnswer = true
    await host.fake.connect(f.url)
    await until(() => f.hub.connected(host.id))
    await f.tick([owner])
    await host.fake.next(`reset`)
    await until(async () => (await deviceRow(id)).state === `failed`)
    expect(await openable(id)).toContain(OLD)

    // Done: the old disk and the backups are gone, and so are their keys.
    await db.update(cloudDevices).set({ state: `resetting` }).where(eq(cloudDevices.id, id))
    await request(id, `reset`)
    await f.tick([owner])
    await host.fake.next(`reset`)
    await until(async () => (await deviceRow(id)).state === `running`)
    const key = host.fake.vms.get(id)!.diskKey
    expect(key).not.toBe(OLD)
    expect(await openable(id)).toEqual([key])
    expect((await deviceRow(id)).lastBackupAt).toBeNull()
  })

  it(`the restart of a crashed device boots its disk again, whatever becomes of the answer`, async () => {
    for (const how of [`answered`, `refused`, `lost, not run`, `lost, run`] as const) {
      const f = await fleet()
      const host = await f.host()
      const owner = await user()
      await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 24 * 60 * MIN) })
      const lastBackupAt = new Date(f.now().getTime() - 60 * MIN)
      const id = await device(owner, { state: `failed`, hostId: host.id, vmState: `failed`, lastBackupAt, firstUseAt: lastBackupAt })
      host.fake.vms.set(id, { ...vm(OLD), state: `failed` })
      await host.fake.connect(f.url)
      await until(() => f.hub.connected(host.id))
      await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `restart`, callerId: owner, id }))
      if (how === `refused`) host.fake.failNext.resume = `vm is Failed, not suspended`
      if (how.startsWith(`lost`)) host.fake.autoAnswer = false
      await f.tick([owner])
      expect(await host.fake.next(`resume`)).toMatchObject({ vmId: id, diskKey: OLD })
      if (how.startsWith(`lost`)) {
        host.fake.close()
        await until(() => !f.hub.connected(host.id))
        await f.settled()
        if (how === `lost, run`) host.fake.vms.get(id)!.state = `running`
        host.fake.autoAnswer = true
        await host.fake.connect(f.url)
        await until(() => f.hub.connected(host.id))
        await f.tick([owner])
        if (how === `lost, not run`) await host.fake.next(`resume`)
      }
      await f.settled()
      const state = how === `refused` ? `failed` : `running`
      await until(async () => (await deviceRow(id)).vmState === state)
      await f.tick([owner])
      await f.settled()
      expect(await deviceRow(id)).toMatchObject({ state, vmState: state, lastBackupAt, firstUseAt: lastBackupAt })
      expect(await db.select().from(cloudDeviceEvents).where(and(eq(cloudDeviceEvents.cloudDeviceId, id), isNull(cloudDeviceEvents.handledAt)))).toEqual([])
      expect(host.fake.received.filter((c) => [`reset`, `suspend`, `resume`, `create`].includes(c.type))).toEqual([])
      expect(await openable(id)).toEqual([OLD])
      expect(host.fake.vms.get(id)!.diskKey).toBe(OLD)
      host.fake.close()
      await until(() => !f.hub.connected(host.id))
    }
  })

  it(`a host that was silent and comes back with the disk: no restart ever resets it`, async () => {
    for (const used of [true, false]) {
      const f = await fleet()
      const host = await f.host()
      const owner = await user()
      await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 24 * 60 * MIN) })
      const id = await device(owner, { state: `running`, hostId: host.id, vmState: `running`, firstUseAt: used ? f.now() : null })
      host.fake.vms.set(id, vm(OLD, `running`, 0))
      await f.lose(host)
      await f.tick([owner])
      expect(await deviceRow(id)).toMatchObject({ hostId: null, restorePending: true })
      host.fake.vms.get(id)!.state = `suspended`
      await host.fake.connect(f.url)
      await until(() => f.hub.connected(host.id))
      await db.update(cloudDevices).set({ state: `running` }).where(eq(cloudDevices.id, id))
      const passes = async () => {
        for (let i = 0; i < 4; i++) {
          await db.update(cloudDevices).set({ retryAt: null }).where(eq(cloudDevices.id, id))
          await f.tick([owner])
          await f.settled()
          host.fake.meters()
          await new Promise((r) => setTimeout(r, 30))
        }
      }
      await passes()
      if ((await deviceRow(id)).state === `failed`) {
        await db.transaction((tx) => runCloudAction(sqlCloudStore(tx), { action: `restart`, callerId: owner, id }))
        await passes()
      }
      expect(host.fake.received.map((c) => c.type)).not.toContain(`reset`)
      expect(host.fake.vms.get(id)).toMatchObject({ state: `running`, diskKey: OLD })
      expect(await deviceRow(id)).toMatchObject({ state: `running`, hostId: host.id })
      expect(await openable(id)).toEqual([OLD])
      host.fake.close()
      await until(() => !f.hub.connected(host.id))
    }
  })

  it(`the reset for a restart of a VM that is up, lost before it ran, goes out again`, async () => {
    const f = await fleet()
    const host = await f.host()
    const owner = await user()
    const id = await device(owner, { hostId: host.id, vmState: `running`, step: `signingIn` })
    host.fake.vms.set(id, vm(OLD, `running`, 0))
    await request(id, `restart`)
    host.fake.autoAnswer = false
    await f.tick([owner])
    await host.fake.next(`reset`)
    host.fake.close()
    await until(() => !f.hub.connected(host.id))
    await f.settled()
    host.fake.autoAnswer = true
    await host.fake.connect(f.url)
    await until(() => f.hub.connected(host.id))
    await f.tick([owner])
    await host.fake.next(`reset`)
    await f.settled()
    expect(await current(id)).toBe(host.fake.vms.get(id)!.diskKey)
    expect(await db.select().from(cloudDeviceEvents).where(and(eq(cloudDeviceEvents.cloudDeviceId, id), isNull(cloudDeviceEvents.handledAt)))).toEqual([])
  })

  it(`a guest that signs in right before the reset of a restart goes out keeps its disk`, async () => {
    const f = await fleet()
    const host = await f.host()
    const owner = await user()
    const id = await device(owner, { hostId: host.id, vmState: `running`, step: `signingIn` })
    const wish = await request(id, `restart`)
    const store = sqlHubStore()
    await db.insert(cliInstallTokens).values({ userId: owner, cloudDeviceId: id, tokenHash: `disk-keys-${id8()}`, expiresAt: new Date(Date.now() + 15 * MIN), createdAt: new Date(Date.now() - MIN), usedAt: new Date() })
    // (by the store itself: the hub would send it at once)
    await db.insert(cloudHostCommands).values({ hostId: host.id, deviceId: id, type: `reset`, meta: { eventId: wish, vmState: `running` } })
    expect((await store.claim([host.id], `elsewhere`, new Date())).filter((c) => c.type === `reset`)).toEqual([])
    expect(await openable(id)).toEqual([OLD])
    expect((await db.select().from(cloudDeviceEvents).where(eq(cloudDeviceEvents.id, wish)))[0]!.handledAt).not.toBeNull()
  })

  it(`a confirmed delete takes every key along`, async () => {
    const f = await fleet()
    const host = await f.host()
    const owner = await user()
    const id = await device(owner, { state: `deleted`, hostId: host.id, vmState: `running` })
    await db.insert(cloudRetiredDiskKeys).values({ deviceId: id, hostId: host.id, ciphertext: sealSecret(`cd`.repeat(32), cloudDiskKeySlot(id)) })
    host.fake.vms.set(id, vm(OLD))
    host.fake.autoAnswer = false
    await request(id, `delete`)
    await f.tick([owner])
    const cmd = await host.fake.next(`delete`)
    expect(await openable(id)).toHaveLength(2)
    host.fake.answer(cmd)
    await until(async () => (await deviceRow(id)).diskKeyCiphertext === null)
    expect(await retired(id)).toEqual([])
  })

  it(`the host is lost before it answers a reset: the device goes on with the key of its backups`, async () => {
    for (const name of [`reset`, `restart`] as const) {
      const f = await fleet()
      const one = await f.host()
      const owner = await user()
      const vmState = name === `reset` ? (`running` as const) : (`failed` as const)
      const id = await device(owner, { state: name === `reset` ? `resetting` : `running`, hostId: one.id, vmState, step: name === `reset` ? null : `booting`, lastBackupAt: new Date() })
      one.fake.vms.set(id, { ...vm(OLD), state: vmState })
      one.fake.autoAnswer = false
      await request(id, name)
      // Sent twice, never answered.
      const sent: string[] = []
      for (let i = 0; i < 2; i++) {
        await f.tick([owner])
        const cmd = await one.fake.next(`reset`)
        if (cmd.type === `reset`) sent.push(cmd.diskKey)
        one.fake.close()
        await until(() => !f.hub.connected(one.id))
        await f.settled()
        await one.fake.connect(f.url)
        await until(() => f.hub.connected(one.id))
      }
      await f.lose(one)
      await f.tick([owner])
      expect(await deviceRow(id)).toMatchObject({ hostId: null })
      expect(await current(id)).toBe(OLD)
      // One of the newer ones may be what that host's disk has.
      expect((await openable(id)).sort()).toEqual([OLD, ...sent].sort())

      const two = await f.host()
      // They press Reset again; a send wakes the other one.
      await f.tick([owner])
      await db.update(cloudDevices).set({ state: name === `reset` ? `resetting` : `running` }).where(eq(cloudDevices.id, id))
      if (name === `reset`) await request(id, `reset`)
      await f.tick([owner])
      // The reset is what they asked for; the restart wants the device back.
      const type = name === `reset` ? `create` : `restoreBackup`
      expect(await two.fake.next(type)).toMatchObject({ vmId: id, diskKey: OLD })
      await until(async () => (await deviceRow(id)).state === `running`)
      await f.settled()
      expect(await current(id)).toBe(OLD)
      two.fake.close()
      await until(() => !f.hub.connected(two.id))
    }
  })

  it(`a restart's reset ran and its answer was lost: a later host loss restores with the new key`, async () => {
    const f = await fleet()
    const one = await f.host()
    const owner = await user()
    const id = await device(owner, { hostId: one.id, vmState: `failed`, step: `booting`, lastBackupAt: new Date(f.now().getTime() - 60 * MIN) })
    one.fake.vms.set(id, { ...vm(OLD), state: `failed` })
    const wish = await request(id, `restart`)
    const handled = async () => (await db.select().from(cloudDeviceEvents).where(eq(cloudDeviceEvents.id, wish)))[0]!.handledAt !== null
    const reconnect = async () => {
      await one.fake.connect(f.url)
      await until(() => f.hub.connected(one.id))
    }
    one.fake.autoAnswer = false
    await f.tick([owner])
    const cmd = await one.fake.next(`reset`)
    const key = cmd.type === `reset` ? cmd.diskKey : ``
    one.fake.close()
    await until(() => !f.hub.connected(one.id))
    await f.settled()

    // Back while the reset still runs: the request waits, the old key counts.
    Object.assign(one.fake.vms.get(id)!, { state: `resetting`, diskKey: key, backups: 0 })
    await reconnect()
    await f.tick([owner])
    expect(await handled()).toBe(false)
    expect((await retired(id)).map((r) => r.settledAt)).toEqual([null])

    // It is up: done, and nothing is sent for the request again.
    one.fake.vms.get(id)!.state = `running`
    one.fake.close()
    await until(() => !f.hub.connected(one.id))
    one.fake.autoAnswer = true
    await reconnect()
    await f.tick([owner])
    await f.settled()
    expect(await handled()).toBe(true)
    expect(one.fake.received.filter((c) => c.type === `reset` || c.type === `suspend`)).toEqual([])
    expect(await deviceRow(id)).toMatchObject({ state: `running`, vmState: `running`, lastBackupAt: null })
    expect((await openable(id)).sort()).toEqual([OLD, key].sort())

    // Backed up with the new key, then the host is lost.
    await db.update(cloudDevices).set({ lastBackupAt: f.now() }).where(eq(cloudDevices.id, id))
    await f.lose(one)
    await f.tick([owner])
    expect(await current(id)).toBe(key)
    const two = await f.host()
    await db.update(cloudDevices).set({ state: `running` }).where(eq(cloudDevices.id, id))
    await f.tick([owner])
    expect(await two.fake.next(`restoreBackup`)).toMatchObject({ vmId: id, diskKey: key })
  })

  it(`a backup or a resume that worked with the current key settles the older ones`, async () => {
    for (const type of [`backup`, `resume`] as const) {
      const f = await fleet()
      const host = await f.host()
      const owner = await user()
      const id = await device(owner, { hostId: host.id, vmState: `suspended`, state: `suspended` })
      host.fake.vms.set(id, vm(OLD, `suspended`))
      await db.insert(cloudRetiredDiskKeys).values({ deviceId: id, hostId: host.id, ciphertext: sealSecret(`cd`.repeat(32), cloudDiskKeySlot(id)) })
      await f.hub.enqueue([{ hostId: host.id, deviceId: id, type }])
      await host.fake.next(type)
      await until(async () => (await retired(id))[0]!.settledAt !== null)
      await f.lose(host)
      await f.tick([owner])
      expect(await current(id)).toBe(OLD)
      expect(await openable(id)).toHaveLength(2)
    }
  })

  it(`a backup that began before a reset says nothing about the new key`, async () => {
    const f = await fleet()
    const host = await f.host()
    const owner = await user()
    const id = await device(owner, { hostId: host.id, vmState: `running`, lastBackupAt: f.now() })
    host.fake.vms.set(id, vm(OLD))
    host.fake.autoAnswer = false
    await f.hub.enqueue([{ hostId: host.id, deviceId: id, type: `backup` }])
    const backup = await host.fake.next(`backup`)
    await f.hub.enqueue([{ hostId: host.id, deviceId: id, type: `reset` }])
    await host.fake.next(`reset`)
    host.fake.answer(backup)
    await until(async () => (await db.select().from(cloudHostCommands).where(eq(cloudHostCommands.id, backup.cmdId)))[0]!.handledAt !== null)
    expect((await retired(id)).map((r) => r.settledAt)).toEqual([null])
    // The host is lost before the reset ran: its backups have the old key.
    await f.lose(host)
    await f.tick([owner])
    expect(await current(id)).toBe(OLD)
  })

  it(`up again after two lost resets of a restart: a third one makes the key certain`, async () => {
    const f = await fleet()
    const host = await f.host()
    const owner = await user()
    const id = await device(owner, { hostId: host.id, vmState: `failed`, step: `booting` })
    host.fake.vms.set(id, { ...vm(OLD), state: `failed` })
    await request(id, `restart`)
    host.fake.autoAnswer = false
    const keys: string[] = []
    const cut = async () => {
      host.fake.close()
      await until(() => !f.hub.connected(host.id))
      await f.settled()
    }
    for (let i = 0; i < 2; i++) {
      if (i > 0) {
        await host.fake.connect(f.url)
        await until(() => f.hub.connected(host.id))
      }
      await f.tick([owner])
      const cmd = await host.fake.next(`reset`)
      if (cmd.type === `reset`) keys.push(cmd.diskKey)
      await cut()
    }
    // The first one ran.
    Object.assign(host.fake.vms.get(id)!, { state: `running`, diskKey: keys[0] })
    host.fake.autoAnswer = true
    await host.fake.connect(f.url)
    await until(() => f.hub.connected(host.id))
    await f.tick([owner])
    await host.fake.next(`reset`)
    await f.settled()
    expect(await current(id)).toBe(host.fake.vms.get(id)!.diskKey)
  })

  it(`a backup dropped for its key holds back no wake; failing backups are reported once a day`, async () => {
    const f = await fleet()
    const host = await f.host()
    const owner = await user()
    const id = await device(owner, { hostId: host.id, vmState: `suspended`, state: `running` })
    host.fake.vms.set(id, vm(OLD, `suspended`))
    await db.insert(cloudHostCommands).values({ hostId: host.id, deviceId: id, type: `backup`, claimedBy: `x`, claimedAt: f.now(), handledAt: f.now(), ok: false, error: `no disk key` })
    await f.tick([owner])
    expect(await host.fake.next(`resume`)).toMatchObject({ vmId: id })
    await f.settled()

    const start = f.now()
    const heard = () => alerts.filter((a) => a.message === `cloud device backup failed`).length
    for (const [hours, total] of [[0, 1], [1, 1], [23, 1], [25, 2], [26, 2]] as const) {
      await f.settled()
      await f.tick([await user()], new Date(start.getTime() + hours * 60 * MIN))
      host.fake.failNext.backup = `repository unreachable`
      await f.hub.enqueue([{ hostId: host.id, deviceId: id, type: `backup` }])
      await host.fake.next(`backup`)
      await f.settled()
      expect(heard()).toBe(total)
    }
  })

  it(`the first backup comes after the first use; one that fails never holds the device up`, async () => {
    const f = await fleet()
    const host = await f.host()
    const owner = await user()
    await db.insert(cloudEntitlements).values({ userId: owner, tier: `s`, source: `comp`, startsAt: new Date(Date.now() - 24 * 60 * MIN) })
    const steerId = `cloud-${id8()}`
    const [row] = await db.insert(devices).values({ userId: owner, deviceId: steerId, label: `Cloud S`, kind: `cloud` }).returning({ id: devices.id })
    const id = await device(owner, { hostId: host.id, vmState: `running`, deviceRowId: row!.id })
    host.fake.vms.set(id, vm(OLD, `running`, 0))
    // The NEXT noon: no nightly backup is due, and the clock never runs
    // backwards for the host that is already connected (the hub refuses that).
    const noon = new Date()
    noon.setUTCHours(12, 0, 0, 0)
    if (noon.getTime() < Date.now()) noon.setUTCDate(noon.getUTCDate() + 1)
    const at = (minutes: number) => new Date(noon.getTime() + minutes * MIN)
    await db.update(cloudDevices).set({ createdAt: at(-61), lastActiveAt: at(0), periodStart: at(-61), hostPeriodStart: at(-61) }).where(eq(cloudDevices.id, id))
    const backups = () => host.fake.received.filter((c) => c.type === `backup`).length
    await f.tick([owner], at(0))
    await f.settled()
    expect(backups()).toBe(0)

    // A sign-in is no use yet; a send is.
    await wakeCloudDeviceForSend(owner, steerId, at(1), false)
    expect((await deviceRow(id)).firstUseAt).toBeNull()
    await wakeCloudDeviceForSend(owner, steerId, at(2))
    expect((await deviceRow(id)).firstUseAt).toEqual(at(2))
    await f.tick([owner], at(3))
    await f.settled()
    expect(backups()).toBe(0)
    // Idle: it suspends, and is backed up then. The upload fails.
    host.fake.failNext.backup = `restic backup: repository unreachable`
    await f.tick([owner], at(13))
    await host.fake.next(`suspend`)
    await until(async () => (await deviceRow(id)).vmState === `suspended`)
    await f.tick([owner], at(14))
    await host.fake.next(`backup`)
    await f.settled()
    expect(alerts.some((a) => a.message === `cloud device backup failed`)).toBe(true)
    await f.tick([owner], at(15))
    await f.settled()
    expect(backups()).toBe(0)
    // A send wakes it at once all the same.
    await db.update(cloudDevices).set({ state: `running` }).where(eq(cloudDevices.id, id))
    await f.tick([owner], at(16))
    expect(await host.fake.next(`resume`)).toMatchObject({ vmId: id })
    await until(async () => (await deviceRow(id)).vmState === `running`)
    // Half an hour after the failure it is tried again, and works.
    await db.update(cloudDevices).set({ lastActiveAt: at(44) }).where(eq(cloudDevices.id, id))
    await f.tick([owner], at(45))
    expect(await host.fake.next(`backup`)).toMatchObject({ vmId: id, diskKey: OLD })
    await until(async () => (await deviceRow(id)).lastBackupAt !== null)
    await f.tick([owner], at(46))
    await f.settled()
    expect(backups()).toBe(0)
  })

  it(`at start: a vault key of its own, and every stored key opens`, async () => {
    const signing = { CLOUD_HOST_SIGNING_KEY: `5e`.repeat(32) } as unknown as NodeJS.ProcessEnv
    expect(() => assertDiskKeyVault(signing)).not.toThrow()
    setVault(undefined)
    expect(() => assertDiskKeyVault(signing)).toThrow(/VAULT_KEY/)
    expect(() => assertDiskKeyVault({} as unknown as NodeJS.ProcessEnv)).not.toThrow()

    setVault(RIGHT)
    const id = await device(await user(), {})
    await db.insert(cloudRetiredDiskKeys).values({ deviceId: id, ciphertext: sealSecret(`cd`.repeat(32), cloudDiskKeySlot(id)) })
    const good = await checkDiskKeys()
    setVault(vaultKey(`wrong`))
    const bad = await checkDiskKeys()
    expect(bad.stored).toBe(good.stored)
    expect(bad.unreadable - good.unreadable).toBeGreaterThanOrEqual(2)
    expect(alerts.some((a) => /stored keys do not open/.test(a.message))).toBe(true)

    // A rotation seals the retired ones anew too.
    const next = vaultKey(`next`)
    setVault(next)
    process.env.VAULT_KEYS_RETIRED = RIGHT
    expect(needsReseal((await retired(id))[0]!.ciphertext)).toBe(true)
    await sweepRetiredDiskKeys()
    const [row] = await retired(id)
    expect(isSealed(row!.ciphertext) && !needsReseal(row!.ciphertext)).toBe(true)
    expect(openDiskKey(row!.ciphertext, id)).toEqual({ kind: `ok`, key: `cd`.repeat(32) })
  })
})
