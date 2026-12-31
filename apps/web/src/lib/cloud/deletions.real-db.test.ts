// @vitest-environment node
// Cloud device clean-up on account deletion (deletions.ts) on the REAL
// migrated Postgres, with fake hosts on a REAL WebSocket: the host online,
// offline and back later, refusing at first; the backups of a device that
// sits on no host; an old copy on a host that was lost; a device still being
// created; both account deletions (self, admin); and what must stay: another
// account's VM, a VM the server doesn't know, a restored database's device.
import { afterAll, afterEach, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { cloudDeviceDeletions, cloudDeviceEvents, cloudDevices, cloudHostCommands, cloudHosts, users } from "@/db/schema"
import { filesOneAtATime, probeRealDb } from "@/test/real-db"
import { FakeHost, serveHub, TEST_SIGNER, until, type FakeVm } from "@/test/cloud-fake-host"

vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  getSteerRelayConfig: () => null,
}))

const ready = await probeRealDb(`SELECT to_regclass('cloud_device_deletions') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[cloud deletions.real-db] skipped: ${ready.reason}`)
if (ready.ok) filesOneAtATime(`cloud-hosts`)

const { CloudHostHub } = await import(`@/lib/cloud/hub`)
const { reconcileCloud, sqlHubStore } = await import(`@/lib/cloud/scheduler`)
const { deletionBackoffMs } = await import(`@/lib/cloud/deletions`)
const { deleteUserRowInTx } = await import(`@/lib/account-deletion`)

const MIN = 60_000
const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { users: [] as string[], hosts: [] as string[], devices: [] as string[] }
const cleanups: Array<() => Promise<void> | void> = []

afterEach(async () => {
  for (const c of cleanups.splice(0)) await c()
  if (ready.ok && made.hosts.length) {
    await db.update(cloudHosts).set({ status: `disabled`, connectedTo: null }).where(inArray(cloudHosts.id, made.hosts))
  }
})

afterAll(async () => {
  if (!ready.ok) return
  if (made.devices.length) await db.delete(cloudDeviceDeletions).where(inArray(cloudDeviceDeletions.deviceId, made.devices))
  if (made.users.length) await db.delete(users).where(inArray(users.id, made.users))
  if (made.hosts.length) await db.delete(cloudHosts).where(inArray(cloudHosts.id, made.hosts))
})

async function user(admin = false): Promise<string> {
  const id = `clouddel-${id8()}`
  const now = new Date()
  await db.insert(users).values({ id, name: `Tester`, email: `${id}@cloud.test`, emailVerified: true, isAdmin: admin, createdAt: now, updatedAt: now })
  made.users.push(id)
  return id
}

type DeviceValues = Partial<typeof cloudDevices.$inferInsert>
async function device(owner: string, values: DeviceValues = {}): Promise<string> {
  const [row] = await db
    .insert(cloudDevices)
    .values({ userId: owner, tier: `s`, state: `suspended`, vmState: values.hostId ? `suspended` : null, ...values })
    .returning({ id: cloudDevices.id })
  made.devices.push(row!.id)
  return row!.id
}

const vm = (state: FakeVm[`state`] = `suspended`): FakeVm => ({ state, runningSeconds: 0, egressBytes: 0, diskKey: ``, backups: 1 })
const records = (id: string) => db.select().from(cloudDeviceDeletions).where(eq(cloudDeviceDeletions.deviceId, id))
const commands = (id: string) => db.select().from(cloudHostCommands).where(eq(cloudHostCommands.deviceId, id))
const remove = (id: string) => db.transaction((tx) => deleteUserRowInTx(tx, id))
const received = (host: FakeHost, type: string, id: string) => host.received.filter((c) => c.type === type && c.vmId === id).length

/** A hub of the test's own; its clock is the test's. */
async function rig() {
  let clock = new Date()
  const hub = new CloudHostHub(sqlHubStore(), { log: () => {}, now: () => clock, signer: TEST_SIGNER, tickMs: 0 })
  const server = await serveHub(hub)
  cleanups.push(() => server.close(), () => hub.stop())
  const mine = new Map<string, FakeHost>()
  return {
    hub,
    async host() {
      const fake = new FakeHost(`test-${id8()}`)
      fake.clock = () => clock.getTime()
      const [row] = await db.insert(cloudHosts).values({ name: fake.name, publicKey: fake.publicKeyHex }).returning({ id: cloudHosts.id })
      made.hosts.push(row!.id)
      mine.set(row!.id, fake)
      cleanups.push(() => fake.close())
      return { fake, id: row!.id }
    },
    async connect(h: { fake: FakeHost; id: string }) {
      await h.fake.connect(server.url)
      await until(() => hub.connected(h.id))
    },
    async disconnect(h: { fake: FakeHost; id: string }) {
      h.fake.close()
      await until(async () => (await db.select().from(cloudHosts).where(eq(cloudHosts.id, h.id)))[0]!.connectedTo === null)
    },
    /** One pass `minutes` later, for these deleted devices. */
    async tick(deletedDeviceIds: string[], minutes = 0, userIds: string[] = []) {
      // The clock moves only once every command sent is settled.
      await until(async () => (await db.select().from(cloudHostCommands).where(inArray(cloudHostCommands.deviceId, deletedDeviceIds))).every((c) => c.handledAt))
      clock = new Date(clock.getTime() + minutes * MIN)
      for (const id of mine.keys()) if (hub.connected(id)) await db.update(cloudHosts).set({ lastSeenAt: clock }).where(eq(cloudHosts.id, id))
      return reconcileCloud(clock, db, hub, { userIds, deletedDeviceIds })
    },
  }
}

/** What the delete action writes (devices.ts). */
async function personDeletes(id: string) {
  await db.transaction(async (tx) => {
    await tx.update(cloudDevices).set({ state: `deleted`, deletedAt: new Date() }).where(eq(cloudDevices.id, id))
    await tx.insert(cloudDeviceEvents).values({ cloudDeviceId: id, kind: `action`, name: `delete`, fromState: `suspended`, toState: `deleted` })
  })
}
const deviceRow = async (id: string) => (await db.select().from(cloudDevices).where(eq(cloudDevices.id, id)))[0]!

describe.skipIf(!ready.ok)(`a person deletes one device (real db)`, () => {
  it(`the host is offline, then refuses: repeated until it confirms`, async () => {
    const r = await rig()
    const h = await r.host()
    const owner = await user()
    const id = await device(owner, { hostId: h.id, diskKeyCiphertext: `sealed`, lastBackupAt: new Date() })
    h.fake.vms.set(id, vm())
    await personDeletes(id)
    await r.tick([id], 0, [owner])
    expect((await records(id)).map((x) => x.hostId).sort()).toEqual([h.id, null].sort())
    expect(await commands(id)).toEqual([])
    const [event] = await db.select().from(cloudDeviceEvents).where(eq(cloudDeviceEvents.cloudDeviceId, id))
    expect(event!.handledAt).not.toBeNull()

    h.fake.failNext.delete = `rm: device busy`
    await r.connect(h)
    await r.tick([id], 1, [owner])
    await h.fake.next(`delete`)
    await until(async () => (await records(id)).some((x) => x.lastError === `rm: device busy`))
    expect(await deviceRow(id)).toMatchObject({ hostId: h.id, diskKeyCiphertext: `sealed` })
    await r.tick([id], 5, [owner])
    expect(h.fake.received.filter((c) => c.type === `delete`)).toEqual([])

    await r.tick([id], 6, [owner])
    await h.fake.next(`delete`)
    await until(async () => (await records(id)).length === 0)
    expect(await deviceRow(id)).toMatchObject({ state: `deleted`, hostId: null, vmState: null, diskKeyCiphertext: null })
    expect(h.fake.vms.has(id)).toBe(false)
    // The record is gone for good: nothing is sent again.
    await r.tick([id], 60, [owner])
    expect(h.fake.received.filter((c) => c.type === `delete`)).toEqual([])
  })

  it(`its own host still has it after all: found by the next report`, async () => {
    const r = await rig()
    const h = await r.host()
    const owner = await user()
    const id = await device(owner, { hostId: h.id, state: `deleted` })
    h.fake.vms.set(id, vm())
    await r.connect(h)
    await until(async () => (await records(id)).length === 1)
    await r.tick([id], 1, [owner])
    await h.fake.next(`delete`)
    await until(async () => (await records(id)).length === 0)
  })

  it(`a create still queued when the person deletes never goes out`, async () => {
    const r = await rig()
    const h = await r.host()
    const owner = await user()
    const id = await device(owner, { hostId: h.id, state: `creating`, vmState: null })
    await db.insert(cloudHostCommands).values({ hostId: h.id, deviceId: id, type: `create` })
    await personDeletes(id)
    await r.connect(h)
    await until(async () => (await commands(id)).every((c) => c.handledAt))
    expect(received(h.fake, `create`, id)).toBe(0)
    await r.tick([id], 1, [owner])
    await until(async () => (await records(id)).length === 0)
  })
})

describe.skipIf(!ready.ok)(`cloud device clean-up on account deletion (real db)`, () => {
  it(`the host is online: it deletes at once, the record goes; another account's VM stays`, async () => {
    const r = await rig()
    const h = await r.host()
    const [leaving, staying] = [await user(), await user()]
    const [gone, kept] = [await device(leaving, { hostId: h.id }), await device(staying, { hostId: h.id })]
    h.fake.vms.set(gone, vm()).set(kept, vm())
    await r.connect(h)

    await remove(leaving)
    expect(await db.select().from(cloudDevices).where(eq(cloudDevices.id, gone))).toEqual([])
    // The host and the backups; nothing that names the person.
    const rows = await records(gone)
    expect(rows.map((x) => x.hostId).sort()).toEqual([h.id, null].sort())
    expect(JSON.stringify(rows)).not.toContain(leaving)
    expect(await records(kept)).toEqual([])

    await r.tick([gone])
    expect(await h.fake.next(`delete`)).toMatchObject({ vmId: gone })
    await until(async () => (await records(gone)).length === 0)
    expect([...h.fake.vms.keys()]).toEqual([kept])
    await r.tick([gone], 1)
    expect(h.fake.received.filter((c) => c.type === `delete`)).toEqual([])
  })

  it(`the host is offline: the record waits, and the host deletes once it is back`, async () => {
    const r = await rig()
    const h = await r.host()
    const owner = await user()
    const id = await device(owner, { hostId: h.id })
    h.fake.vms.set(id, vm(`running`))
    await remove(owner)
    await r.tick([id])
    await r.tick([id], 3 * 24 * 60)
    expect(await records(id)).toHaveLength(2)
    expect(await commands(id)).toEqual([])

    await r.connect(h)
    await r.tick([id], 1)
    expect(await h.fake.next(`delete`)).toMatchObject({ vmId: id })
    await until(async () => (await records(id)).length === 0)
    expect(h.fake.vms.has(id)).toBe(false)
    expect(received(h.fake, `suspend`, id)).toBe(0)
  })

  it(`a refused delete is tried again after the backoff, a lost answer at once`, async () => {
    const r = await rig()
    const h = await r.host()
    const owner = await user()
    const id = await device(owner, { hostId: h.id })
    h.fake.vms.set(id, vm())
    await r.connect(h)
    await remove(owner)

    h.fake.failNext.delete = `wipe backups: unreachable`
    await r.tick([id])
    await h.fake.next(`delete`)
    await until(async () => (await records(id)).some((x) => x.attempts === 1))
    expect((await records(id)).find((x) => x.hostId)).toMatchObject({ attempts: 1, lastError: `wipe backups: unreachable` })
    await r.tick([id], 9)
    expect(received(h.fake, `delete`, id)).toBe(0)

    // Sent, but the connection drops before the answer.
    h.fake.autoAnswer = false
    await r.tick([id], 2)
    await h.fake.next(`delete`)
    await r.disconnect(h)
    expect(await records(id)).toHaveLength(2)
    h.fake.autoAnswer = true
    await r.connect(h)
    await r.tick([id])
    await h.fake.next(`delete`)
    await until(async () => (await records(id)).length === 0)
  })

  it(`on no host: any host wipes the backups; the lost host's old copy goes when it is back`, async () => {
    const r = await rig()
    const [lost, other] = [await r.host(), await r.host()]
    const owner = await user()
    const id = await device(owner, { lastBackupAt: new Date(), restorePending: true })
    await db.insert(cloudDeviceEvents).values({ cloudDeviceId: id, kind: `system`, name: `hostLost`, detail: { hostId: lost.id } })
    lost.fake.vms.set(id, vm(`running`))
    await r.connect(other)
    await remove(owner)
    expect((await records(id)).map((x) => x.hostId).sort()).toEqual([lost.id, null].sort())

    await r.tick([id])
    expect(await other.fake.next(`delete`)).toMatchObject({ vmId: id })
    await until(async () => (await records(id)).length === 1)
    expect((await records(id))[0]!.hostId).toBe(lost.id)

    await r.connect(lost)
    await r.tick([id], 1)
    expect(await lost.fake.next(`delete`)).toMatchObject({ vmId: id })
    await until(async () => (await records(id)).length === 0)
  })

  it(`the backups go to another host after a refusal`, async () => {
    const r = await rig()
    const hosts = [await r.host(), await r.host()]
    const owner = await user()
    const id = await device(owner, { lastBackupAt: new Date() })
    for (const h of hosts) {
      await r.connect(h)
      h.fake.failNext.delete = `unknown vm ${id}`
    }
    await remove(owner)
    await r.tick([id])
    await until(async () => (await records(id))[0]?.attempts === 1)
    await r.tick([id], 11)
    await until(async () => (await records(id))[0]?.attempts === 2)
    expect(hosts.map((h) => received(h.fake, `delete`, id))).toEqual([1, 1])
    await r.tick([id], 21)
    await until(async () => (await records(id)).length === 0)
  })

  it(`a copy on a host the history doesn't name is found when that host reports it`, async () => {
    const r = await rig()
    const h = await r.host()
    const owner = await user()
    const id = await device(owner, { lastBackupAt: new Date() })
    await remove(owner)
    expect((await records(id)).map((x) => x.hostId)).toEqual([null])
    h.fake.vms.set(id, vm(`running`))
    await r.connect(h)
    expect((await records(id)).map((x) => x.hostId).sort()).toEqual([h.id, null].sort())
    await r.tick([id])
    await until(async () => (await records(id)).length === 0)
    expect(h.fake.vms.has(id)).toBe(false)
    expect(received(h.fake, `suspend`, id)).toBe(0)
  })

  it(`still being created: the delete waits for the host's create; never placed: nothing to record`, async () => {
    const r = await rig()
    const h = await r.host()
    const [owner, queued] = [await user(), await user()]
    const id = await device(owner, { state: `creating`, hostId: h.id, vmState: null })
    const waiting = await device(queued, { state: `creating`, queued: true })
    await db.insert(cloudDeviceEvents).values({ cloudDeviceId: waiting, kind: `action`, name: `create`, detail: { tier: `s` } })
    await r.connect(h)
    const [create] = await db
      .insert(cloudHostCommands)
      .values({ hostId: h.id, deviceId: id, type: `create`, claimedBy: r.hub.processId, claimedAt: new Date() })
      .returning({ id: cloudHostCommands.id })
    await remove(owner)
    await remove(queued)
    expect(await records(waiting)).toEqual([])

    await reconcileCloud(new Date(), db, r.hub, { userIds: [], deletedDeviceIds: [id] })
    expect((await commands(id)).map((c) => c.type)).toEqual([`create`])
    // It finishes: the VM is there, then deleted.
    h.fake.vms.set(id, vm(`running`))
    h.fake.send({ type: `result`, cmdId: create!.id, ok: true, error: null, state: `running` })
    await r.tick([id])
    await h.fake.next(`delete`)
    await until(async () => (await records(id)).length === 0)
    expect(h.fake.vms.has(id)).toBe(false)
  })

  it(`a VM the server doesn't know is stopped, never deleted`, async () => {
    const r = await rig()
    const h = await r.host()
    const unknown = crypto.randomUUID()
    h.fake.vms.set(unknown, vm(`running`))
    await r.connect(h)
    expect(await h.fake.next(`suspend`)).toMatchObject({ vmId: unknown })
    await r.tick([unknown])
    // Not even a delete somebody queued goes out without a record.
    await r.hub.enqueue([{ hostId: h.id, deviceId: unknown, type: `delete`, stale: true }])
    await until(async () => (await commands(unknown)).some((c) => c.error === `undeliverable`))
    expect(received(h.fake, `delete`, unknown)).toBe(0)
    expect(h.fake.vms.has(unknown)).toBe(true)
  })

  it(`a restored database: the account and its device are back, nothing is deleted`, async () => {
    const errors = vi.spyOn(console, `error`).mockImplementation(() => {})
    cleanups.push(() => errors.mockRestore())
    const r = await rig()
    const h = await r.host()
    const owner = await user()
    const id = await device(owner, { hostId: h.id, lastBackupAt: new Date() })
    h.fake.vms.set(id, vm())
    const [person] = await db.select().from(users).where(eq(users.id, owner))
    const [row] = await db.select().from(cloudDevices).where(eq(cloudDevices.id, id))
    await remove(owner)
    // An older state of both tables beside a record from after it…
    await db.insert(users).values(person!)
    await db.insert(cloudDevices).values(row!)
    await r.connect(h)
    await r.tick([id])
    await r.hub.enqueue([{ hostId: h.id, deviceId: id, type: `delete`, stale: true }])
    await until(async () => (await commands(id)).some((c) => c.error === `undeliverable`))
    expect(await records(id)).toHaveLength(2)
    expect(errors).toHaveBeenCalledWith(expect.stringMatching(/names a device that exists/))
    // …and one without it.
    await db.delete(cloudDeviceDeletions).where(eq(cloudDeviceDeletions.deviceId, id))
    await r.tick([id], 1)
    expect(received(h.fake, `delete`, id)).toBe(0)
    expect(h.fake.vms.has(id)).toBe(true)
  })

  it(`a clean-up that fails holds nobody else's command back`, async () => {
    const errors = vi.spyOn(console, `error`).mockImplementation(() => {})
    cleanups.push(() => errors.mockRestore())
    const r = await rig()
    const h = await r.host()
    const [leaving, staying] = [await user(), await user()]
    const gone = await device(leaving, { hostId: h.id })
    // Asleep by its state, running on the host: it gets a suspend.
    const kept = await device(staying, { hostId: h.id, vmState: `running` })
    h.fake.vms.set(gone, vm()).set(kept, vm(`running`))
    await r.connect(h)
    await remove(leaving)
    const broken = new Proxy(db, {
      get(target, key) {
        if (key !== `select`) return Reflect.get(target, key, target) as unknown
        return (...args: Parameters<typeof db.select>) => {
          const query = target.select(...args)
          return { from: (table: never) => {
            if (table === (cloudDeviceDeletions as never)) throw new Error(`no deletions today`)
            return query.from(table)
          } }
        }
      },
    })
    await reconcileCloud(new Date(), broken, r.hub, { userIds: [staying], deletedDeviceIds: [gone] })
    expect(await h.fake.next(`suspend`)).toMatchObject({ vmId: kept })
    expect(errors).toHaveBeenCalledWith(expect.stringMatching(/not planned/), expect.any(Error))
    expect(h.fake.vms.has(gone)).toBe(true)
    // The next pass makes up for it.
    await r.tick([gone])
    await until(async () => (await records(gone)).length === 0)
    expect([...h.fake.vms.keys()]).toEqual([kept])
  })

  it(`a deletion that rolls back records nothing`, async () => {
    const h = await (await rig()).host()
    const owner = await user()
    const id = await device(owner, { hostId: h.id })
    await expect(
      db.transaction(async (tx) => {
        await deleteUserRowInTx(tx, owner)
        throw new Error(`later step`)
      })
    ).rejects.toThrow(`later step`)
    expect(await records(id)).toEqual([])
    expect(await db.select().from(cloudDevices).where(eq(cloudDevices.id, id))).toHaveLength(1)
  })

  it(`a create in the same moment is recorded or refused, never missed`, async () => {
    const owner = await user()
    const h = await (await rig()).host()
    let release!: () => void
    const held = new Promise<void>((resolve) => (release = resolve))
    let inserted!: () => void
    const isIn = new Promise<void>((resolve) => (inserted = resolve))
    const create = db.transaction(async (tx) => {
      const [row] = await tx.insert(cloudDevices).values({ userId: owner, tier: `s`, hostId: h.id }).returning({ id: cloudDevices.id })
      made.devices.push(row!.id)
      inserted()
      await held
      return row!.id
    })
    await isIn
    const deletion = remove(owner)
    await until(async () => {
      const waiting = await db.execute(sql`SELECT 1 FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND query ILIKE '%users%for update%'`)
      return waiting.rows.length > 0
    })
    release()
    const id = await create
    await deletion
    expect((await records(id)).map((x) => x.hostId).sort()).toEqual([h.id, null].sort())
  })

  it(`both account deletions record it: the person's own and an admin's`, async () => {
    const { usersRouter } = await import(`@/lib/trpc/users`)
    const { adminRouter } = await import(`@/lib/trpc/admin`)
    const h = await (await rig()).host()
    const [self, target, admin] = [await user(), await user(), await user(true)]
    const [a, b] = [await device(self, { hostId: h.id }), await device(target, { hostId: h.id })]
    const ctx = (id: string, isAdmin: boolean) =>
      ({ db, session: { user: { id, isAdmin, email: `${id}@cloud.test` }, session: { id: `s-${id}` } }, headers: new Headers(), request: new Request(`http://localhost/`) }) as never
    await usersRouter.createCaller(ctx(self, false)).deleteAccount({ confirm: true })
    await adminRouter.createCaller(ctx(admin, true)).deleteUser({ userId: target })
    expect(await db.select().from(users).where(inArray(users.id, [self, target]))).toEqual([])
    for (const id of [a, b]) expect((await records(id)).map((x) => x.hostId).sort()).toEqual([h.id, null].sort())
  })

  it(`waits 10 min, 20, 40 … at most a day`, () => {
    expect([1, 2, 3, 20].map((n) => deletionBackoffMs(n) / MIN)).toEqual([10, 20, 40, 1440])
  })
})
