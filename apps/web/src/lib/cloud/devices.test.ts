import cloudDeviceFixture from "@exp/domain-contract/fixtures/cloud-device.json" with { type: "json" }
import { describe, expect, it } from "vitest"
import { TRPCError } from "@trpc/server"
import { CLOUD_DEVICE, type CloudState } from "@exp/domain-contract/cloud-device"
import { currentUsage, registerKind, runCloudAction, type CloudDeviceRow, type CloudStore } from "./devices"

// #EXP-2363: the server's actions replay fixtures/cloud-device.json
// `actionCases` end to end: the store answers the case's world, the action
// either throws THE refusal (code + copy) and writes nothing, or writes the
// case's state and one `action` event row.

const OWNER = `user-owner`
const MATE = `user-mate`
const DEVICE_ID = `0b8f6c2e-3a51-4c07-9d1e-6f1b2a3c4d5e`

type World = {
  state: CloudState | null
  entitled: boolean
  hoursLeft: boolean
  capacity: boolean
  periodEnd: string
  shared?: boolean
  insertError?: unknown
}

function row(state: CloudState): CloudDeviceRow {
  return {
    id: DEVICE_ID,
    userId: OWNER,
    deviceRowId: `11111111-2222-4333-8444-555555555555`,
    sharedTeamIds: [],
    tier: `s`,
    state,
    queued: false,
    step: null,
    starterTeamId: null,
    starterRepositoryId: null,
    imageVersion: `2026.12.03`,
    periodStart: new Date(`2026-12-01T00:00:00Z`),
    activeSeconds: 0,
    egressBytes: 0,
    diskBytes: 1_000,
    lastActiveAt: null,
    deletedAt: null,
    hostId: null,
    vmState: null,
    flags: {},
    authSessionId: null,
    diskKeyCiphertext: null,
    meterSeconds: 0,
    meterEgressBytes: 0,
    hostPeriodStart: null,
    restorePending: false,
    lastBackupAt: null,
    backupDeferred: false,
    firstUseAt: null,
    backupRetryAt: null,
    retryAt: null,
    restoreFailures: 0,
    busySent: null,
    createdAt: new Date(`2026-12-01T00:00:00Z`),
    updatedAt: new Date(`2026-12-01T00:00:00Z`),
  }
}

function fakeStore(world: World) {
  const device = world.state === null ? null : row(world.state)
  const writes: Array<{ kind: string; value: Record<string, unknown> }> = []
  const store: CloudStore = {
    // A day before the period ends: the case's hours are this period's.
    now: () => new Date(Date.parse(world.periodEnd) - 86_400_000),
    device: async () => device,
    liveDeviceOf: async () => (device && device.state !== `deleted` ? device : null),
    sharedWith: async () => world.shared ?? true,
    entitlementTier: async () => (world.entitled ? `s` : null),
    usage: async () => ({
      periodStart: `2026-11-01T00:00:00Z`,
      periodEnd: world.periodEnd,
      activeSeconds: world.hoursLeft ? 0 : CLOUD_DEVICE.tiers.s.activeHours * 3600,
    }),
    hasCapacity: async () => world.capacity,
    defaultImage: async () => `2026.12.04`,
    insert: async (value) => {
      if (world.insertError) throw world.insertError
      writes.push({ kind: `insert`, value })
      return { ...row(value.state as CloudState), ...value } as CloudDeviceRow
    },
    update: async (_id, value) => {
      writes.push({ kind: `update`, value })
      return { ...device!, ...value } as CloudDeviceRow
    },
    event: async (value) => {
      writes.push({ kind: `event`, value })
    },
    mintInstallToken: async (_userId, cloudDeviceId) => {
      writes.push({ kind: `token`, value: { cloudDeviceId } })
      return `expi_for_${cloudDeviceId}`
    },
  }
  return { store, writes }
}

const run = (store: CloudStore, action: string, callerId: string) =>
  runCloudAction(
    store,
    action === `create` ? { action: `create`, callerId } : ({ action, callerId, id: DEVICE_ID } as never)
  )

describe(`cloud actions replay cloud-device.json actionCases`, () => {
  it.each(cloudDeviceFixture.actionCases.map((c) => [c.name, c] as const))(`%s`, async (_name, c) => {
    const { store, writes } = fakeStore(c as World)
    const callerId = c.caller === `owner` ? OWNER : MATE
    const expected = c.expected as { ok: boolean; state?: string; queued?: boolean; code?: string; message?: string }
    if (!expected.ok) {
      const error = await run(store, c.action, callerId).then(
        () => null,
        (e: unknown) => e
      )
      expect(error).toBeInstanceOf(TRPCError)
      expect((error as TRPCError).code).toBe(expected.code)
      expect((error as TRPCError).message).toBe(expected.message)
      expect(writes).toEqual([])
      return
    }
    const done = await run(store, c.action, callerId)
    expect(done.device.state).toBe(expected.state)
    expect(done.queued).toBe(expected.queued)
    const events = writes.filter((w) => w.kind === `event`)
    expect(events).toHaveLength(1)
    // A create's guest signs in with a token of its own device.
    expect(done.installToken !== undefined).toBe(c.action === `create` || c.action === `reset`)
    expect(events[0].value).toMatchObject({
      kind: `action`,
      name: c.action,
      toState: expected.state,
      actorUserId: callerId,
    })
  })
})

describe(`cloud actions beyond the fixture's world`, () => {
  const world: World = { state: `running`, entitled: true, hoursLeft: true, capacity: true, periodEnd: `2027-01-01T00:00:00Z` }

  it(`a device that is not shared with the caller does not exist for them`, async () => {
    const { store, writes } = fakeStore({ ...world, shared: false })
    await expect(run(store, `suspend`, MATE)).rejects.toMatchObject({
      code: `NOT_FOUND`,
      message: CLOUD_DEVICE.refusals.notFound.copy,
    })
    expect(writes).toEqual([])
  })

  it(`two creates racing: the unique index answers alreadyExists`, async () => {
    const { store } = fakeStore({
      ...world,
      state: null,
      insertError: Object.assign(new Error(`dup`), { code: `23505`, constraint: `uniq_cloud_devices_live_user` }),
    })
    await expect(run(store, `create`, OWNER)).rejects.toMatchObject({
      code: `CONFLICT`,
      message: CLOUD_DEVICE.refusals.alreadyExists.copy,
    })
  })

  it(`create starts at the first progress step on the default image and carries the period's hours`, async () => {
    const { store, writes } = fakeStore({ ...world, state: null })
    await run(store, `create`, OWNER)
    expect(writes[0]).toEqual({
      kind: `insert`,
      value: expect.objectContaining({
        userId: OWNER,
        tier: `s`,
        state: `creating`,
        queued: false,
        step: CLOUD_DEVICE.createSteps[0].key,
        imageVersion: `2026.12.04`,
        periodStart: new Date(`2026-11-01T00:00:00Z`),
        activeSeconds: 0,
      }),
    })
  })

  it(`reset starts over on a new disk; delete stamps deleted_at and removes the backups`, async () => {
    const reset = fakeStore(world)
    await run(reset.store, `reset`, OWNER)
    expect(reset.writes[0].value).toMatchObject({ state: `resetting`, step: CLOUD_DEVICE.createSteps[0].key, diskBytes: 0 })

    const del = fakeStore(world)
    await run(del.store, `delete`, OWNER)
    expect(del.writes[0].value).toMatchObject({ state: `deleted`, deletedAt: expect.any(Date) })
    expect(del.writes[1].value).toMatchObject({ name: `delete`, fromState: `running`, detail: { removeBackups: true } })
  })
})

describe(`guest install tokens and the register kind`, () => {
  const world: World = { state: null, entitled: true, hoursLeft: true, capacity: true, periodEnd: `2027-01-01T00:00:00Z` }

  it(`create and reset mint the device's token; nothing else does`, async () => {
    const create = fakeStore(world)
    const made = await run(create.store, `create`, OWNER)
    expect(made.installToken).toBe(`expi_for_${made.device.id}`)
    const reset = fakeStore({ ...world, state: `running` })
    expect((await run(reset.store, `reset`, OWNER)).installToken).toBe(`expi_for_${DEVICE_ID}`)
    const suspend = fakeStore({ ...world, state: `running` })
    expect((await run(suspend.store, `suspend`, OWNER)).installToken).toBeUndefined()
    expect(suspend.writes.some((w) => w.kind === `token`)).toBe(false)
  })

  it(`the kind comes from the token, never from the guest's claim`, () => {
    expect(registerKind(`server`, `cd-1`)).toBe(`cloud`)
    expect(registerKind(`desktop`, `cd-1`)).toBe(`cloud`)
    expect(registerKind(`cloud`, `cd-1`)).toBe(`cloud`)
    expect(registerKind(`cloud`, null)).toBeNull()
    expect(registerKind(`server`, null)).toBe(`server`)
    expect(registerKind(`desktop`, null)).toBe(`desktop`)
  })
})

describe(`currentUsage`, () => {
  it(`keeps a running period and rolls a passed one over to nothing used`, () => {
    const usage = { periodStart: `2026-12-01T00:00:00Z`, periodEnd: `2027-01-01T00:00:00Z`, activeSeconds: 42 }
    expect(currentUsage(usage, new Date(`2026-12-20T00:00:00Z`))).toBe(usage)
    expect(currentUsage(usage, new Date(`2027-01-02T10:00:00Z`))).toEqual({
      periodStart: `2027-01-02T10:00:00Z`,
      periodEnd: `2027-02-02T10:00:00Z`,
      activeSeconds: 0,
    })
    expect(currentUsage(null, new Date(`2027-01-31T00:00:00Z`)).periodEnd).toBe(`2027-02-28T00:00:00Z`)
  })
})
