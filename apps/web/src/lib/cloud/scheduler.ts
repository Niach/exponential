// #EXP-2366: the cloud devices' scheduler. `reconcileCloud` runs on the
// session watchdog's one-minute tick (and is kicked right after an action, a
// wake and a host's result): it loads the fleet, lets the pure reducer
// (reconcile.ts) decide, writes its patches (each conditional on the state
// it read, so a person's concurrent action wins), and sends the commands
// through this process's hub. The SQL `HubStore` applies what hosts report:
// VM states, the hours and egress (`meters`, deltas of the host's period
// counters), results (booted, failed, backups) and abuse audit rows.
//
// Secrets: the per-device LUKS key lives sealed in the vault
// (`cloud_devices.disk_key_ciphertext`, `cloudDiskKeySlot`) and goes to the
// host on create, resume, reset, backup and restore, never anywhere else;
// the guest's install token is minted fresh at every create/reset dispatch
// (`mintCloudInstallToken`, which replaces any older one).
//
// ONE PROCESS: the hub holds the sockets of the hosts connected to this
// process; host-lost is the database's `last_seen_at`, so it holds across
// replicas, but commands only reach hosts connected here.
import { randomBytes } from "node:crypto"
import { and, asc, eq, inArray, isNull, ne, or, sql } from "drizzle-orm"
import { captureMessage } from "@sentry/core"
import { transition, type CloudState, type CloudTier } from "@exp/domain-contract/cloud-device"
import { db } from "@/db/connection"
import { cloudDeviceEvents, cloudDevices, cloudHosts, cloudImages } from "@/db/schema"
import { mintCloudInstallToken } from "@/lib/auth/cli-install-token"
import { cloudDiskKeySlot, openSecret, sealSecret } from "@/lib/emcp/vault"
import { CloudHostHub, type HubStore, type StaleVm } from "./hub"
import type { HostCommandBody, VmState } from "./protocol"
import {
  deviceName,
  reconcile,
  type DevicePatch,
  type DeviceView,
  type HostView,
  type PendingEvent,
  type PlannedCommand,
  type ReconcileOutput,
} from "./reconcile"

type Db = typeof db

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const VM_STATES: ReadonlySet<string> = new Set([`creating`, `running`, `suspended`, `resetting`, `failed`])
const asVm = (s: string | null): VmState | null => (s && VM_STATES.has(s) ? (s as VmState) : null)

// ── Disk keys ──────────────────────────────────────────────────────────────

/** A new LUKS key (32 random bytes, hex as the host takes it). */
export const newDiskKey = () => randomBytes(32).toString(`hex`)

async function diskKey(database: Db, deviceId: string, fresh: boolean): Promise<string> {
  if (!fresh) {
    const [row] = await database
      .select({ sealed: cloudDevices.diskKeyCiphertext })
      .from(cloudDevices)
      .where(eq(cloudDevices.id, deviceId))
    const open = openSecret(row?.sealed ?? null, cloudDiskKeySlot(deviceId))
    if (open) return open
  }
  const key = newDiskKey()
  await database
    .update(cloudDevices)
    .set({ diskKeyCiphertext: sealSecret(key, cloudDiskKeySlot(deviceId)) })
    .where(eq(cloudDevices.id, deviceId))
  return key
}

async function storedDiskKey(database: Db, deviceId: string): Promise<string | null> {
  const [row] = await database
    .select({ sealed: cloudDevices.diskKeyCiphertext })
    .from(cloudDevices)
    .where(eq(cloudDevices.id, deviceId))
  return openSecret(row?.sealed ?? null, cloudDiskKeySlot(deviceId))
}

// ── What hosts report ──────────────────────────────────────────────────────

async function staleVms(database: Db, hostId: string, vms: Array<{ vmId: string; state: VmState }>): Promise<StaleVm[]> {
  const ids = vms.map((v) => v.vmId).filter((id) => UUID.test(id))
  if (ids.length === 0) return []
  const rows = await database
    .select({ id: cloudDevices.id, hostId: cloudDevices.hostId, state: cloudDevices.state })
    .from(cloudDevices)
    .where(inArray(cloudDevices.id, ids))
  const byId = new Map(rows.map((r) => [r.id, r]))
  const stale: StaleVm[] = []
  for (const vm of vms) {
    const row = byId.get(vm.vmId)
    if (row?.hostId === hostId) continue
    // A deleted device's leftover goes; a copy of a device that moved on
    // (its host was lost and came back) is stopped, never deleted: a host's
    // delete wipes the device's backups too, which the live copy needs.
    if (row?.state === `deleted`) stale.push({ vmId: vm.vmId, command: `delete` })
    else if (vm.state === `running`) stale.push({ vmId: vm.vmId, command: `suspend` })
  }
  return stale
}

/** The VM states a host reports for the devices placed on it (absent = null). */
async function applyVmStates(database: Db, hostId: string, vms: Array<{ vmId: string; state: VmState }>) {
  const placed = await database
    .select({ id: cloudDevices.id, vmState: cloudDevices.vmState })
    .from(cloudDevices)
    .where(and(eq(cloudDevices.hostId, hostId), ne(cloudDevices.state, `deleted`)))
  const reported = new Map(vms.map((v) => [v.vmId, v.state]))
  for (const row of placed) {
    const next = reported.get(row.id) ?? null
    if (next !== row.vmState) {
      await database.update(cloudDevices).set({ vmState: next }).where(eq(cloudDevices.id, row.id))
    }
  }
}

async function systemEvent(
  database: Db,
  deviceId: string,
  event: Parameters<typeof transition>[1],
  detail: Record<string, unknown> | null,
  extra: Partial<typeof cloudDevices.$inferInsert> = {}
): Promise<boolean> {
  const [row] = await database.select({ state: cloudDevices.state }).from(cloudDevices).where(eq(cloudDevices.id, deviceId))
  if (!row) return false
  const next = transition(row.state as CloudState, event)
  await database.insert(cloudDeviceEvents).values({
    cloudDeviceId: deviceId,
    kind: `system`,
    name: event,
    fromState: row.state,
    toState: next,
    detail,
    handledAt: new Date(),
  })
  if (!next) return false
  const updated = await database
    .update(cloudDevices)
    .set({ state: next, ...extra })
    .where(and(eq(cloudDevices.id, deviceId), eq(cloudDevices.state, row.state)))
    .returning({ id: cloudDevices.id })
  return updated.length > 0
}

async function hostEvent(database: Db, deviceId: string, name: string, detail: Record<string, unknown>) {
  if (!UUID.test(deviceId)) return
  await database
    .insert(cloudDeviceEvents)
    .values({ cloudDeviceId: deviceId, kind: `host`, name, detail, handledAt: new Date() })
    .catch((err: unknown) => console.warn(`[cloud] host event ${name} for ${deviceId} not written`, err))
}

export function sqlHubStore(database: Db = db): HubStore {
  return {
    async hostByName(name) {
      const [row] = await database
        .select({ id: cloudHosts.id, publicKey: cloudHosts.publicKey, status: cloudHosts.status })
        .from(cloudHosts)
        .where(eq(cloudHosts.name, name))
      return row ?? null
    },
    async hello(hostId, frame, now) {
      await database
        .update(cloudHosts)
        .set({ capacity: frame.capacity, version: frame.version, lastSeenAt: now })
        .where(eq(cloudHosts.id, hostId))
      await applyVmStates(database, hostId, frame.vms)
      return staleVms(database, hostId, frame.vms)
    },
    async seen(hostId, now) {
      await database.update(cloudHosts).set({ lastSeenAt: now }).where(eq(cloudHosts.id, hostId))
    },
    async meters(hostId, reports, now) {
      await database.update(cloudHosts).set({ lastSeenAt: now }).where(eq(cloudHosts.id, hostId))
      for (const r of reports) {
        if (!UUID.test(r.vmId)) continue
        const seconds = Math.floor(r.runningSeconds)
        const egress = Math.floor(r.egressBytes)
        // What grew since the last report; a counter below the last one
        // restarted (a new period, a VM placed anew) and counts from 0.
        await database
          .update(cloudDevices)
          .set({
            activeSeconds: sql`${cloudDevices.activeSeconds} + (CASE WHEN ${seconds}::bigint >= ${cloudDevices.meterSeconds} THEN ${seconds}::bigint - ${cloudDevices.meterSeconds} ELSE ${seconds}::bigint END)::int`,
            egressBytes: sql`${cloudDevices.egressBytes} + (CASE WHEN ${egress}::bigint >= ${cloudDevices.meterEgressBytes} THEN ${egress}::bigint - ${cloudDevices.meterEgressBytes} ELSE ${egress}::bigint END)`,
            meterSeconds: seconds,
            meterEgressBytes: egress,
            vmState: r.state,
            flags: r.throttled
              ? sql`${cloudDevices.flags} || '{"egressThrottled": true}'::jsonb`
              : sql`${cloudDevices.flags} - 'egressThrottled'`,
          })
          .where(and(eq(cloudDevices.id, r.vmId), eq(cloudDevices.hostId, hostId), ne(cloudDevices.state, `deleted`)))
      }
      await applyVmStates(
        database,
        hostId,
        reports.map((r) => ({ vmId: r.vmId, state: r.state }))
      )
      return staleVms(
        database,
        hostId,
        reports.map((r) => ({ vmId: r.vmId, state: r.state }))
      )
    },
    async result(pending, frame, now) {
      const id = pending.deviceId
      const own = and(eq(cloudDevices.id, id), eq(cloudDevices.hostId, pending.hostId))
      if (!frame.ok) {
        const error = frame.error ?? `unknown error`
        if (pending.type === `backup` && error.startsWith(`deferred:`)) {
          await database.update(cloudDevices).set({ backupDeferred: true }).where(own)
          return
        }
        await hostEvent(database, id, `${pending.type}Failed`, { hostId: pending.hostId, error })
        if (pending.type === `create` && /exists/.test(error)) return
        if (pending.type === `create` || pending.type === `reset`) {
          await systemEvent(database, id, `failed`, { hostId: pending.hostId, error })
        }
        return
      }
      const vmState = frame.state
      switch (pending.type) {
        case `create`:
        case `reset`:
        case `restoreBackup`: {
          await database
            .update(cloudDevices)
            .set({ vmState, lastActiveAt: now, ...(pending.type === `restoreBackup` ? { restorePending: false } : {}) })
            .where(own)
          if (vmState === `running`) {
            const [row] = await database.select({ step: cloudDevices.step }).from(cloudDevices).where(eq(cloudDevices.id, id))
            const step = row?.step === `reserving` || row?.step === `booting` ? { step: `signingIn` } : {}
            await systemEvent(database, id, `booted`, { hostId: pending.hostId }, step)
          }
          return
        }
        case `resume`:
          await database.update(cloudDevices).set({ vmState, lastActiveAt: now }).where(own)
          return
        case `suspend`:
          await database.update(cloudDevices).set({ vmState }).where(own)
          return
        case `delete`:
          await database
            .update(cloudDevices)
            .set({ hostId: null, vmState: null, diskKeyCiphertext: null })
            .where(eq(cloudDevices.id, id))
          return
        case `newPeriod`:
          await database
            .update(cloudDevices)
            .set({
              hostPeriodStart: new Date(String(pending.meta?.periodStart)),
              meterSeconds: 0,
              meterEgressBytes: 0,
            })
            .where(own)
          return
        case `backup`: {
          const backup = frame.backup
          await database
            .update(cloudDevices)
            .set({ backupDeferred: false, ...(backup ? { lastBackupAt: new Date(backup.atMs) } : {}) })
            .where(own)
          if (backup) await hostEvent(database, id, `backup`, { hostId: pending.hostId, ...backup })
          return
        }
        default:
          return
      }
    },
    async audit(hostId, events) {
      for (const e of events) {
        if (!UUID.test(e.vmId)) continue
        const [row] = await database
          .select({ id: cloudDevices.id, hostId: cloudDevices.hostId })
          .from(cloudDevices)
          .where(eq(cloudDevices.id, e.vmId))
        if (!row) continue
        await hostEvent(database, e.vmId, `audit`, { hostId, ...e })
        if (row.hostId !== hostId) continue
        const flag = e.kind === `miner` ? `miner` : e.kind === `egress` ? `egressThrottled` : null
        if (flag) {
          await database
            .update(cloudDevices)
            .set({
              flags:
                e.action === `cleared`
                  ? sql`${cloudDevices.flags} - ${flag}::text`
                  : sql`${cloudDevices.flags} || jsonb_build_object(${flag}::text, ${e.action}::text)`,
            })
            .where(eq(cloudDevices.id, e.vmId))
        }
        // The watchdog suspended a miner: the device IS suspended (else the
        // level rule would resume it); a session send wakes it again.
        if (e.kind === `miner` && e.action === `suspended`) {
          await database
            .update(cloudDevices)
            .set({ state: `suspended`, vmState: `suspended` })
            .where(and(eq(cloudDevices.id, e.vmId), eq(cloudDevices.state, `running`)))
        }
      }
    },
  }
}

// ── The hub of this process ────────────────────────────────────────────────

const HUB = Symbol.for(`exp.cloud.hub`)
type Global = typeof globalThis & { [HUB]?: CloudHostHub }

/** The process's hub (one per process, also across bundle chunks). */
export function cloudHub(): CloudHostHub {
  const g = globalThis as Global
  g[HUB] ??= new CloudHostHub(sqlHubStore(), { onChange: () => kickCloudScheduler() })
  return g[HUB]
}

/** Tests: a hub of their own (null = back to the default). */
export function setCloudHub(hub: CloudHostHub | null): void {
  const g = globalThis as Global
  if (hub) g[HUB] = hub
  else delete g[HUB]
}

// ── The tick ───────────────────────────────────────────────────────────────

/** Tests: reconcile only these members' devices (parallel suites share
 *  the database). */
export type CloudScope = { userIds: readonly string[] }

async function loadSnapshot(database: Db, hub: CloudHostHub, now: Date, scope?: CloudScope) {
  const mine = scope ? inArray(cloudDevices.userId, [...scope.userIds]) : undefined
  const hostRows = await database.select().from(cloudHosts).where(ne(cloudHosts.status, `disabled`))
  const hosts: HostView[] = hostRows.map((h) => ({
    id: h.id,
    name: h.name,
    capacity: h.capacity,
    maxVms: h.maxVms,
    status: h.status,
    lastSeenAt: h.lastSeenAt,
    connected: hub.connected(h.id),
  }))
  const events = await database
    .select({ id: cloudDeviceEvents.id, deviceId: cloudDeviceEvents.cloudDeviceId, name: cloudDeviceEvents.name, createdAt: cloudDeviceEvents.createdAt })
    .from(cloudDeviceEvents)
    .where(
      and(
        eq(cloudDeviceEvents.kind, `action`),
        isNull(cloudDeviceEvents.handledAt),
        scope
          ? inArray(cloudDeviceEvents.cloudDeviceId, database.select({ id: cloudDevices.id }).from(cloudDevices).where(mine))
          : undefined
      )
    )
    .orderBy(asc(cloudDeviceEvents.createdAt), asc(cloudDeviceEvents.id))
  const withEvents = [...new Set(events.map((e) => e.deviceId))]
  const rows = await database
    .select()
    .from(cloudDevices)
    .where(
      and(
        or(ne(cloudDevices.state, `deleted`), withEvents.length > 0 ? inArray(cloudDevices.id, withEvents) : sql`false`),
        mine
      )
    )
  const busy = await database.execute(sql`
    SELECT cd.id,
      count(s.id) FILTER (WHERE s.busy OR s.background OR s.status = 'queued')::int AS busy,
      max(greatest(s.last_turn_at, s.last_activity_at)) AS last_turn
    FROM cloud_devices cd
    JOIN devices d ON d.id = cd.device_row_id
    JOIN sessions s ON s.device_id = d.device_id AND s.status <> 'ended'
    WHERE cd.state <> 'deleted'
    GROUP BY cd.id`)
  const busyBy = new Map(
    (busy.rows as Array<{ id: string; busy: number; last_turn: string | Date | null }>).map((r) => [
      r.id,
      { busy: Number(r.busy), lastTurn: r.last_turn ? new Date(r.last_turn) : null },
    ])
  )
  const devices: DeviceView[] = rows.map((d) => ({
    id: d.id,
    userId: d.userId,
    tier: d.tier as CloudTier,
    state: d.state as CloudState,
    queued: d.queued,
    step: d.step,
    imageVersion: d.imageVersion,
    hostId: d.hostId,
    vmState: asVm(d.vmState),
    lastActiveAt: d.lastActiveAt,
    periodStart: d.periodStart,
    hostPeriodStart: d.hostPeriodStart,
    activeSeconds: d.activeSeconds,
    restorePending: d.restorePending,
    lastBackupAt: d.lastBackupAt,
    backupDeferred: d.backupDeferred,
    busySessions: busyBy.get(d.id)?.busy ?? 0,
    lastTurnAt: busyBy.get(d.id)?.lastTurn ?? null,
    createdAt: d.createdAt,
  }))
  const inflight = hub.inflight()
  return {
    input: {
      now,
      hosts,
      devices,
      events: events as PendingEvent[],
      inflight: inflight.commands,
      backingUp: inflight.backups,
      retryAfter: hub.retryAfter,
    },
  }
}

function patchColumns(patch: DevicePatch): Partial<typeof cloudDevices.$inferInsert> {
  const { diskKey, ...rest } = patch
  return { ...rest, ...(diskKey === null ? { diskKeyCiphertext: null } : {}) }
}

/** Write the reducer's output; the devices whose write lost a race (a
 *  person acted meanwhile) are returned so their commands are not sent. */
async function writeOutput(database: Db, out: ReconcileOutput, states: Map<string, string>): Promise<Set<string>> {
  const raced = new Set<string>()
  await database.transaction(async (tx) => {
    for (const [id, patch] of out.patches) {
      const updated = await tx
        .update(cloudDevices)
        .set(patchColumns(patch))
        .where(and(eq(cloudDevices.id, id), eq(cloudDevices.state, states.get(id)!)))
        .returning({ id: cloudDevices.id })
      if (updated.length === 0) raced.add(id)
    }
    const events = out.events.filter((e) => !raced.has(e.deviceId))
    if (events.length > 0) {
      await tx.insert(cloudDeviceEvents).values(
        events.map((e) => ({
          cloudDeviceId: e.deviceId,
          kind: e.kind,
          name: e.name,
          fromState: e.fromState,
          toState: e.toState,
          detail: e.detail ?? null,
          handledAt: new Date(),
        }))
      )
    }
    if (out.handled.length > 0) {
      await tx.update(cloudDeviceEvents).set({ handledAt: new Date() }).where(inArray(cloudDeviceEvents.id, out.handled))
    }
  })
  return raced
}

async function defaultImage(database: Db): Promise<string | null> {
  const [row] = await database
    .select({ version: cloudImages.version })
    .from(cloudImages)
    .where(and(eq(cloudImages.isDefault, true), isNull(cloudImages.retiredAt)))
    .limit(1)
  return row?.version ?? null
}

/** Fill in a planned command's secrets and send it. */
async function dispatch(
  database: Db,
  hub: CloudHostHub,
  plan: PlannedCommand,
  row: typeof cloudDevices.$inferSelect,
  now: Date
): Promise<boolean> {
  // Nothing is minted or keyed for a host this process cannot reach.
  if (!hub.connected(plan.hostId)) return false
  const tier = row.tier as CloudTier
  const vmId = row.id
  const image = row.imageVersion ?? (await defaultImage(database))
  const needsImage = plan.type === `create` || plan.type === `reset` || plan.type === `resume` || plan.type === `restoreBackup`
  if (needsImage && !image) {
    console.warn(`[cloud] no guest image for ${vmId}: ${plan.type} waits`)
    return false
  }
  let body: HostCommandBody
  let meta: Record<string, unknown> | undefined
  switch (plan.type) {
    case `create`: {
      const diskKeyHex = await diskKey(database, vmId, false)
      const { token } = await mintCloudInstallToken(database, row.userId, vmId, now)
      if (!row.imageVersion) await database.update(cloudDevices).set({ imageVersion: image }).where(eq(cloudDevices.id, vmId))
      body = { type: `create`, vmId, tier, imageVersion: image!, deviceName: deviceName(tier), installToken: token, diskKey: diskKeyHex }
      break
    }
    case `reset`: {
      // A new disk under a new key; the guest signs in again.
      const diskKeyHex = await diskKey(database, vmId, true)
      const { token } = await mintCloudInstallToken(database, row.userId, vmId, now)
      body = { type: `reset`, vmId, imageVersion: image!, installToken: token, diskKey: diskKeyHex }
      break
    }
    case `restoreBackup`: {
      const diskKeyHex = await storedDiskKey(database, vmId)
      if (!diskKeyHex) {
        // No key, no backup to open: the next tick resets it.
        await database.update(cloudDevices).set({ restorePending: false, lastBackupAt: null, hostId: null }).where(eq(cloudDevices.id, vmId))
        return false
      }
      body = { type: `restoreBackup`, vmId, tier, imageVersion: image!, deviceName: deviceName(tier), diskKey: diskKeyHex }
      break
    }
    case `resume`:
      body = { type: `resume`, vmId, imageVersion: image!, diskKey: (await storedDiskKey(database, vmId)) ?? `` }
      break
    case `backup`:
      body = { type: `backup`, vmId, diskKey: (await storedDiskKey(database, vmId)) ?? `` }
      break
    case `newPeriod`:
      body = { type: `newPeriod`, vmId }
      meta = { periodStart: row.periodStart.toISOString() }
      break
    case `suspend`:
    case `delete`:
      body = { type: plan.type, vmId }
      break
  }
  return hub.send(plan.hostId, vmId, body, meta)
}

let alerting = false
const lostLogged = new Set<string>()

export type CloudTickResult = { commands: number; patched: number; lostHosts: number; fleetRam: number }

/** One reconcile pass (the watchdog's minute, or a kick). */
export async function reconcileCloud(
  now: Date = new Date(),
  database: Db = db,
  hub: CloudHostHub = cloudHub(),
  scope?: CloudScope
): Promise<CloudTickResult> {
  const { input } = await loadSnapshot(database, hub, now, scope)
  if (input.devices.length === 0 && input.hosts.length === 0) return { commands: 0, patched: 0, lostHosts: 0, fleetRam: 0 }
  const out = reconcile(input)
  const raced = await writeOutput(database, out, new Map(input.devices.map((d) => [d.id, d.state])))
  let sent = 0
  for (const plan of out.commands) {
    if (raced.has(plan.deviceId)) continue
    const [row] = await database.select().from(cloudDevices).where(eq(cloudDevices.id, plan.deviceId))
    if (!row) continue
    if (await dispatch(database, hub, plan, row, now).catch((err: unknown) => {
      console.error(`[cloud] ${plan.type} of ${plan.deviceId} failed`, err)
      return false
    })) sent += 1
  }
  // #EXP-2367: each VM's host hears whether a session of it is busy.
  for (const d of input.devices) {
    const hostId = out.patches.get(d.id)?.hostId ?? d.hostId
    if (hostId && d.state !== `deleted`) hub.syncBusy(hostId, d.id, d.busySessions > 0)
  }
  for (const hostId of out.lostHosts) {
    if (lostLogged.has(hostId)) continue
    lostLogged.add(hostId)
    const name = input.hosts.find((h) => h.id === hostId)?.name ?? hostId
    console.error(`[cloud] host ${name} lost: its devices restore from their backups on the next wake`)
    captureMessage(`cloud host ${name} lost`, { level: `error`, fingerprint: [`cloud-host-lost`, hostId] })
  }
  for (const id of lostLogged) if (input.hosts.find((h) => h.id === id && h.connected)) lostLogged.delete(id)
  // The capacity alert: once on crossing 80 % of the fleet's RAM, again
  // after it fell below (log + diagnostics only; ordering a box is a person's).
  if (out.fleet.alert && !alerting) {
    const pct = Math.round(out.fleet.fraction * 100)
    console.warn(`[cloud] fleet RAM at ${pct} % (${out.fleet.usedMb} of ${out.fleet.totalMb} MB)`)
    captureMessage(`cloud fleet RAM at ${pct} %`, { level: `warning`, fingerprint: [`cloud-capacity`] })
  }
  alerting = out.fleet.alert
  return { commands: sent, patched: out.patches.size, lostHosts: out.lostHosts.length, fleetRam: out.fleet.fraction }
}

// ── Kicks ──────────────────────────────────────────────────────────────────

let running: Promise<unknown> | null = null
let again = false

/** Reconcile soon (after an action, a wake, a host's result): coalesced,
 *  never two passes at once. */
export function kickCloudScheduler(): void {
  // Only a process with hosts on its sockets has anything to send.
  if (cloudHub().connectedHosts().length === 0) return
  if (running) {
    again = true
    return
  }
  running = reconcileCloud()
    .catch((err: unknown) => console.error(`[cloud] reconcile failed`, err))
    .finally(() => {
      running = null
      if (again) {
        again = false
        kickCloudScheduler()
      }
    })
}

/** The watchdog's minute: one pass after any running one. */
export async function cloudTick(now: Date = new Date()): Promise<CloudTickResult> {
  while (running) await running
  const pass = reconcileCloud(now)
  running = pass.catch(() => undefined)
  try {
    return await pass
  } finally {
    running = null
    if (again) {
      again = false
      kickCloudScheduler()
    }
  }
}

/** Tests: wait for a kicked pass to finish. */
export async function cloudSchedulerIdle(): Promise<void> {
  while (running) await running
}
