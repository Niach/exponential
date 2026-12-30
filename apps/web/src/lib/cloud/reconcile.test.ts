// #EXP-2366: the scheduler's reducer. The spec's fixture (cloud-device.json)
// replays through it: every `transitionCases` state × event as the fleet
// situation that raises the event, every `suspendCases` input as a running
// device on a live host. Then placement, host lost, wake, restore, reset,
// restart, delete, the period, backups and the capacity alert.
import cloudDeviceFixture from "@exp/domain-contract/fixtures/cloud-device.json" with { type: "json" }
import { describe, expect, it } from "vitest"
import { CLOUD_DEVICE, type CloudState, type CloudTier } from "@exp/domain-contract/cloud-device"
import { firstFit, fleetRam } from "./placement"
import { BACKUP_EVERY_MS, reconcile, type DeviceView, type HostView, type ReconcileInput } from "./reconcile"

const NOW = new Date(`2026-12-03T12:00:00Z`)
const MIN = 60_000

function host(over: Partial<HostView> = {}): HostView {
  return {
    id: `h1`,
    name: `hel-1`,
    capacity: { vcpu: 16, ramMb: 64 * 1024, diskGb: 1000 },
    maxVms: 150,
    status: `active`,
    lastSeenAt: new Date(NOW.getTime() - 30_000),
    connected: true,
    ...over,
  }
}

function device(over: Partial<DeviceView> = {}): DeviceView {
  return {
    id: `d1`,
    userId: `u1`,
    tier: `s`,
    state: `running`,
    queued: false,
    step: `repository`,
    imageVersion: `v1`,
    hostId: `h1`,
    vmState: `running`,
    lastActiveAt: new Date(NOW.getTime() - MIN),
    periodStart: new Date(`2026-12-01T00:00:00Z`),
    hostPeriodStart: new Date(`2026-12-01T00:00:00Z`),
    activeSeconds: 3600,
    restorePending: false,
    restoreFailures: 0,
    lastBackupAt: new Date(NOW.getTime() - 60 * MIN),
    backupDeferred: false,
    busySessions: 0,
    lastTurnAt: null,
    createdAt: new Date(`2026-12-01T00:00:00Z`),
    ...over,
  }
}

function run(over: Partial<ReconcileInput>) {
  return reconcile({
    now: NOW,
    hosts: [host()],
    devices: [device()],
    events: [],
    inflight: new Set(),
    backingUp: new Set(),
    retryAfter: new Map(),
    ...over,
  })
}

/** The situation in which the fleet raises `event` for a device in `state`. */
function situation(state: CloudState, event: string): Partial<ReconcileInput> {
  switch (event) {
    case `booted`:
      return { devices: [device({ state, vmState: `running` })] }
    case `failed`:
    case `crashed`:
      return { devices: [device({ state, vmState: `failed` })] }
    case `hostLost`:
      return { hosts: [host({ lastSeenAt: new Date(NOW.getTime() - 4 * MIN), connected: false })], devices: [device({ state })] }
    case `idle`:
      return { devices: [device({ state, lastActiveAt: new Date(NOW.getTime() - 11 * MIN) })] }
    case `hoursUsedUp`:
      return { devices: [device({ state, activeSeconds: 60 * 3600 })] }
    default:
      throw new Error(`no situation for ${event}`)
  }
}

describe(`the spec's transitions, through the reducer`, () => {
  // `restoreFailed` comes from a host's result, not a tick: the store
  // raises it (scheduler.real-db.test.ts replays `restoreCases`).
  it.each(cloudDeviceFixture.transitionCases.filter((c) => c.event !== `restoreFailed`))(`$name`, ({ state, event, expected }) => {
    const out = run(situation(state as CloudState, event))
    const next = out.patches.get(`d1`)?.state ?? state
    expect(next).toBe(expected ?? state)
  })
})

describe(`the spec's idle suspend, through the reducer`, () => {
  it.each(cloudDeviceFixture.suspendCases)(`$name`, (c) => {
    const out = run({
      now: new Date(c.now),
      hosts: [host({ lastSeenAt: new Date(Date.parse(c.now) - 30_000) })],
      devices: [
        device({
          state: c.state as CloudState,
          // The VM where the state put it.
          vmState: c.state === `running` ? `running` : c.state === `suspended` ? `suspended` : `creating`,
          tier: c.tier as CloudTier,
          busySessions: c.busySessions,
          lastActiveAt: new Date(c.lastActiveAt),
          activeSeconds: c.activeSeconds,
          createdAt: new Date(`2026-12-01T00:00:00Z`),
          lastBackupAt: new Date(c.now),
        }),
      ],
    })
    const suspended = out.commands.find((cmd) => cmd.type === `suspend`)
    if (c.expected === null) {
      expect(suspended).toBeUndefined()
    } else {
      expect(suspended).toEqual({ type: `suspend`, deviceId: `d1`, hostId: `h1` })
      expect(out.patches.get(`d1`)?.state).toBe(`suspended`)
      expect(out.events.find((e) => e.kind === `system`)?.name).toBe(c.expected)
    }
  })

  it(`counts from the newest turn, and a busy session keeps it active`, () => {
    const out = run({
      devices: [device({ lastActiveAt: new Date(NOW.getTime() - 30 * MIN), lastTurnAt: new Date(NOW.getTime() - 2 * MIN) })],
    })
    expect(out.commands).toEqual([])
    const busy = run({ devices: [device({ busySessions: 1, lastActiveAt: new Date(NOW.getTime() - 30 * MIN) })] })
    expect(busy.patches.get(`d1`)?.lastActiveAt).toEqual(NOW)
  })
})

describe(`placement`, () => {
  const big = { vcpu: 16, ramMb: 8 * 1024, diskGb: 100 }
  it(`first fit by name: RAM, then disk, then the VM cap`, () => {
    const a = { id: `a`, name: `a`, capacity: big, maxVms: 150 }
    const b = { id: `b`, name: `b`, capacity: big, maxVms: 150 }
    expect(firstFit([b, a], [], `m`)?.id).toBe(`a`)
    // a's RAM is taken by two running M (8 GB): b.
    const twoM = [
      { hostId: `a`, tier: `m`, state: `running` },
      { hostId: `a`, tier: `m`, state: `running` },
    ]
    expect(firstFit([a, b], twoM, `s`)?.id).toBe(`b`)
    // Suspended VMs hold disk only: a has RAM but 4 × 25 GB of disk.
    const disks = Array.from({ length: 4 }, () => ({ hostId: `a`, tier: `m`, state: `suspended` }))
    expect(firstFit([a, b], disks, `s`)?.id).toBe(`b`)
    expect(firstFit([{ ...a, maxVms: 1 }], [{ hostId: `a`, tier: `s`, state: `suspended` }], `s`)).toBeNull()
    expect(firstFit([{ ...a, capacity: null }], [], `s`)).toBeNull()
  })

  it(`a create goes to the first host with room, with a create command`, () => {
    const out = run({ devices: [device({ state: `creating`, hostId: null, vmState: null, step: `reserving` })] })
    expect(out.patches.get(`d1`)).toMatchObject({ hostId: `h1`, queued: false, step: `booting`, meterSeconds: 0 })
    expect(out.commands).toEqual([{ type: `create`, deviceId: `d1`, hostId: `h1` }])
  })

  it(`no host with room anywhere = Queued; room on a host of another process = wait`, () => {
    const queued = run({ hosts: [host({ capacity: { vcpu: 1, ramMb: 1024, diskGb: 5 } })], devices: [device({ state: `creating`, hostId: null, vmState: null })] })
    expect(queued.patches.get(`d1`)).toEqual({ queued: true })
    const elsewhere = run({ hosts: [host({ connected: false })], devices: [device({ state: `creating`, hostId: null, vmState: null })] })
    expect(elsewhere.patches.get(`d1`)).toBeUndefined()
    expect(elsewhere.commands).toEqual([])
  })

  it(`places two creates of one tick on what is left`, () => {
    const small = host({ capacity: { vcpu: 4, ramMb: 2048, diskGb: 100 } })
    const other = host({ id: `h2`, name: `hel-2` })
    const out = run({
      hosts: [small, other],
      devices: [
        device({ id: `d1`, state: `creating`, hostId: null, vmState: null }),
        device({ id: `d2`, state: `creating`, hostId: null, vmState: null }),
      ],
    })
    expect(out.commands.map((c) => c.hostId)).toEqual([`h1`, `h2`])
  })
})

describe(`host lost (after ${CLOUD_DEVICE.hostLostMinutes} minutes)`, () => {
  const lost = host({ lastSeenAt: new Date(NOW.getTime() - CLOUD_DEVICE.hostLostMinutes * MIN), connected: false })
  it(`suspends a running device and marks its restore; a suspended one too`, () => {
    const out = run({ hosts: [lost], devices: [device(), device({ id: `d2`, state: `suspended`, vmState: `suspended` })] })
    expect(out.patches.get(`d1`)).toEqual({ state: `suspended`, hostId: null, vmState: null, restorePending: true })
    expect(out.patches.get(`d2`)).toEqual({ hostId: null, vmState: null, restorePending: true })
    expect(out.lostHosts).toEqual([`h1`])
    expect(out.commands).toEqual([])
  })

  it(`fails a create in flight there`, () => {
    const out = run({ hosts: [lost], devices: [device({ state: `creating`, vmState: null })] })
    expect(out.patches.get(`d1`)).toMatchObject({ state: `failed`, hostId: null, restorePending: false })
  })

  it(`is not lost a minute short`, () => {
    const out = run({ hosts: [host({ lastSeenAt: new Date(NOW.getTime() - 2 * MIN), connected: false })] })
    expect(out.lostHosts).toEqual([])
    expect(out.patches.size).toBe(0)
  })

  it(`the next wake restores the newest backup elsewhere`, () => {
    const out = run({
      hosts: [lost, host({ id: `h2`, name: `hel-2` })],
      devices: [device({ hostId: null, vmState: null, restorePending: true })],
    })
    expect(out.commands).toEqual([{ type: `restoreBackup`, deviceId: `d1`, hostId: `h2` }])
    expect(out.patches.get(`d1`)).toMatchObject({ hostId: `h2`, meterSeconds: 0 })
  })

  it(`no backup to restore = a reset onto a new disk`, () => {
    const out = run({ devices: [device({ hostId: null, vmState: null, restorePending: true, lastBackupAt: null })] })
    expect(out.commands).toEqual([{ type: `create`, deviceId: `d1`, hostId: `h1` }])
    expect(out.patches.get(`d1`)).toMatchObject({ state: `resetting`, diskKey: null, restorePending: false, hostId: `h1` })
    expect(out.events.map((e) => e.name)).toEqual([`reset`])
  })
})

describe(`converging the VM`, () => {
  it(`a woken device's suspended VM resumes`, () => {
    const out = run({ devices: [device({ vmState: `suspended`, lastActiveAt: new Date(NOW.getTime() - 60 * MIN) })] })
    expect(out.commands).toEqual([{ type: `resume`, deviceId: `d1`, hostId: `h1` }])
    expect(out.patches.get(`d1`)?.lastActiveAt).toEqual(NOW)
  })

  it(`a suspended device's running VM suspends; a booted create runs`, () => {
    expect(run({ devices: [device({ state: `suspended` })] }).commands).toEqual([{ type: `suspend`, deviceId: `d1`, hostId: `h1` }])
    const booted = run({ devices: [device({ state: `creating`, step: `booting` })] })
    expect(booted.patches.get(`d1`)).toMatchObject({ state: `running`, step: `signingIn`, lastActiveAt: NOW })
  })

  it(`waits for a command in flight, a failed one's retry time, a disconnected host`, () => {
    const suspended = device({ vmState: `suspended` })
    expect(run({ devices: [suspended], inflight: new Set([`d1`]) }).commands).toEqual([])
    expect(run({ devices: [suspended], retryAfter: new Map([[`d1`, new Date(NOW.getTime() + MIN)]]) }).commands).toEqual([])
    expect(run({ devices: [suspended], hosts: [host({ connected: false })] }).commands).toEqual([])
  })
})

describe(`a restore whose result never came`, () => {
  // `suspended` = the host kept an older copy and refused the restore.
  it.each([`failed`, `suspended`] as const)(`%s: counted and retried after the backoff, then the device fails with an alert`, (vmState) => {
    for (const c of cloudDeviceFixture.restoreCases) {
      const out = run({ devices: [device({ vmState, restorePending: true, restoreFailures: c.failures - 1 })] })
      expect(out.commands).toEqual([])
      const patch = out.patches.get(`d1`)!
      expect(patch).toMatchObject({ hostId: null, vmState: null, restoreFailures: c.failures })
      if (c.expected.verdict === `retry`) {
        expect(patch.state).toBeUndefined()
        expect(patch.retryAt).toEqual(new Date(NOW.getTime() + c.expected.afterMinutes! * MIN))
        expect(out.events.map((e) => e.name)).toEqual([`restoreBackupFailed`])
        expect(out.restoresFailed).toEqual([])
      } else {
        expect(patch).toMatchObject({ state: `failed`, retryAt: null })
        expect(out.events.map((e) => [e.name, e.toState])).toEqual([[`restoreBackupFailed`, null], [`restoreFailed`, `failed`]])
        expect(out.restoresFailed).toEqual([{ deviceId: `d1`, hostId: `h1`, failures: c.failures, error: `no result` }])
      }
    }
  })

  it(`worked: nothing is left to restore, so a later crash is a crash`, () => {
    for (const state of [`running`, `suspended`] as const) {
      const out = run({ devices: [device({ state, restorePending: true, restoreFailures: 2 })] })
      expect(out.patches.get(`d1`)).toMatchObject({ restorePending: false, restoreFailures: 0 })
    }
    const waits = run({ devices: [device({ restorePending: true })], inflight: new Set([`d1`]) })
    expect(waits.patches.get(`d1`)).toBeUndefined()
    expect(run({ devices: [device({ vmState: `failed` })] }).events.map((e) => e.name)).toEqual([`crashed`])
  })
})

describe(`an older copy where a restore is due`, () => {
  it(`is neither resumed nor backed up`, () => {
    const night = new Date(`2026-12-05T03:00:00Z`)
    const old = { vmState: `suspended` as const, lastBackupAt: new Date(`2026-12-03T03:00:00Z`), lastActiveAt: new Date(`2026-12-04T12:00:00Z`) }
    const at = (restorePending: boolean) =>
      run({ now: night, hosts: [host({ lastSeenAt: night })], devices: [device({ ...old, state: `suspended`, restorePending })] }).commands.map((c) => c.type)
    expect(at(false)).toEqual([`backup`])
    expect(at(true)).toEqual([])
    expect(run({ devices: [device({ vmState: `suspended`, restorePending: true })] }).commands).toEqual([])
  })
})

describe(`action events`, () => {
  const ev = (name: string) => [{ id: `e1`, deviceId: `d1`, name, createdAt: NOW }]
  it(`a person's restart or reset of a failed restore starts the count over and restores again`, () => {
    for (const name of [`restart`, `reset`]) {
      const failed = device({ state: `running`, hostId: null, vmState: null, restorePending: true, restoreFailures: 4 })
      const out = run({ events: ev(name), devices: [failed] })
      expect(out.patches.get(`d1`)).toMatchObject({ restoreFailures: 0, retryAt: null })
    }
    // A restart (now running, no host, a backup): the restore goes out.
    const out = run({ events: ev(`restart`), devices: [device({ hostId: null, vmState: null, restorePending: true, restoreFailures: 4 })] })
    expect(out.commands).toEqual([{ type: `restoreBackup`, deviceId: `d1`, hostId: `h1` }])
  })

  it(`a restart of a failed restore whose result never came restores again, never resets`, () => {
    for (const vmState of [`failed`, `suspended`] as const) {
      const out = run({ events: ev(`restart`), devices: [device({ vmState, restorePending: true, restoreFailures: 2 })] })
      expect(out.commands).toEqual([{ type: `restoreBackup`, deviceId: `d1`, hostId: `h1` }])
      expect(out.handled).toEqual([`e1`])
      expect(out.patches.get(`d1`)).toMatchObject({ hostId: `h1`, vmState: null, restoreFailures: 0, retryAt: null })
    }
  })

  it(`create, wake and suspend are the level rule's`, () => {
    for (const name of [`create`, `wake`, `suspend`]) {
      expect(run({ events: ev(name), devices: [device({ state: `suspended`, vmState: `suspended` })] }).handled).toEqual([`e1`])
    }
  })

  it(`restart suspends a running VM (the level rule resumes it), resets a failed one`, () => {
    expect(run({ events: ev(`restart`) }).commands).toEqual([{ type: `suspend`, deviceId: `d1`, hostId: `h1` }])
    expect(run({ events: ev(`restart`), devices: [device({ vmState: `failed` })] }).commands).toEqual([{ type: `reset`, deviceId: `d1`, hostId: `h1`, eventId: `e1` }])
    expect(run({ events: ev(`restart`), devices: [device({ vmState: `suspended` })] }).commands).toEqual([{ type: `resume`, deviceId: `d1`, hostId: `h1` }])
  })

  it(`reset of a placed VM resets it there; unplaced, it is created on a new disk`, () => {
    const placed = run({ events: ev(`reset`), devices: [device({ state: `resetting` })] })
    expect(placed.commands).toEqual([{ type: `reset`, deviceId: `d1`, hostId: `h1`, eventId: `e1` }])
    expect(placed.handled).toEqual([]) // open until the host answered
    const unplaced = run({ events: ev(`reset`), devices: [device({ state: `resetting`, hostId: null, vmState: null, restorePending: true })] })
    expect(unplaced.commands).toEqual([{ type: `create`, deviceId: `d1`, hostId: `h1` }])
    expect(unplaced.patches.get(`d1`)).toMatchObject({ diskKey: null, restorePending: false })
  })

  it(`a reset waits for the device's running backup`, () => {
    const over = { events: ev(`reset`), devices: [device({ state: `resetting` })] }
    const waits = run({ ...over, backingUp: new Set([`d1`]) })
    expect([waits.commands, waits.handled]).toEqual([[], []])
    expect(run({ ...over, backingUp: new Set([`d2`]) }).commands).toEqual([{ type: `reset`, deviceId: `d1`, hostId: `h1`, eventId: `e1` }])
  })

  it(`a delete is recorded at once, whatever the host or an older request; nothing else happens`, () => {
    const cases: Array<Partial<ReconcileInput>> = [
      { devices: [device({ state: `deleted` })] },
      { devices: [device({ state: `deleted`, hostId: null, vmState: null })] },
      { devices: [device({ state: `deleted` })], hosts: [host({ connected: false })] },
      { devices: [device({ state: `deleted` })], hosts: [host({ lastSeenAt: null })] },
      { devices: [device({ state: `deleted` })], inflight: new Set([`d1`]), backingUp: new Set([`d1`]) },
    ]
    for (const over of cases) {
      const events = [...ev(`reset`).map((e) => ({ ...e, id: `e0` })), ...ev(`delete`)]
      const out = run({ ...over, events })
      expect(out.deletions).toEqual([`d1`])
      expect(out.handled).toEqual([`e0`, `e1`])
      expect([out.commands, out.events, [...out.patches]]).toEqual([[], [], []])
    }
  })
})

describe(`periods and backups`, () => {
  it(`a period that ended starts a new one; the host's counters follow`, () => {
    const old = new Date(`2026-11-02T00:00:00Z`)
    const out = run({ devices: [device({ periodStart: old, hostPeriodStart: old, activeSeconds: 99 })] })
    expect(out.patches.get(`d1`)).toMatchObject({ periodStart: NOW, activeSeconds: 0, egressBytes: 0 })
    expect(out.commands).toEqual([{ type: `newPeriod`, deviceId: `d1`, hostId: `h1` }])
  })

  it(`nightly in the window, once a day, only a disk used since; one per host`, () => {
    const night = new Date(`2026-12-03T03:00:00Z`)
    const stale = new Date(night.getTime() - BACKUP_EVERY_MS)
    const at = (over: Partial<DeviceView>) =>
      run({ now: night, hosts: [host({ lastSeenAt: night })], devices: [device({ lastActiveAt: night, lastBackupAt: stale, ...over })] })
    expect(at({}).commands).toEqual([{ type: `backup`, deviceId: `d1`, hostId: `h1` }])
    expect(at({ lastActiveAt: new Date(stale.getTime() - MIN), state: `suspended`, vmState: `suspended` }).commands).toEqual([])
    expect(at({ lastBackupAt: new Date(night.getTime() - MIN) }).commands).toEqual([])
    expect(run({ devices: [device({ lastBackupAt: null })] }).commands).toEqual([])
    const two = run({
      now: night,
      hosts: [host({ lastSeenAt: night })],
      devices: [device({ lastActiveAt: night, lastBackupAt: null }), device({ id: `d2`, lastActiveAt: night, lastBackupAt: null })],
    })
    expect(two.commands).toEqual([{ type: `backup`, deviceId: `d1`, hostId: `h1` }])
  })

  it(`a deferred backup runs after the suspend`, () => {
    const out = run({ devices: [device({ state: `suspended`, vmState: `suspended`, backupDeferred: true })] })
    expect(out.commands).toEqual([{ type: `backup`, deviceId: `d1`, hostId: `h1` }])
  })
})

describe(`the capacity alert`, () => {
  it(`fires at 80 % of the fleet's RAM`, () => {
    const h = host({ capacity: { vcpu: 16, ramMb: 10 * 1024, diskGb: 1000 } })
    const four = Array.from({ length: 4 }, (_, i) => device({ id: `d${i}`, tier: `s`, lastActiveAt: NOW }))
    expect(run({ hosts: [h], devices: four }).fleet).toMatchObject({ fraction: 0.8, alert: true })
    expect(run({ hosts: [h], devices: four.slice(0, 3) }).fleet.alert).toBe(false)
    expect(fleetRam([], []).fraction).toBe(0)
  })
})
