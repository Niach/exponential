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
// MANY PROCESSES: every web process runs the tick; commands are rows
// (`cloud_host_commands`, at most one open per device by index, so two
// passes never double one), claimed and sent by the process holding the
// host's socket (`cloud_hosts.connected_to`; hub.ts). The secrets are
// filled in at that claim, never stored in the row.
import { randomBytes } from "node:crypto"
import { and, asc, eq, exists, gte, inArray, isNotNull, isNull, lt, ne, or, sql } from "drizzle-orm"
import { captureException, captureMessage } from "@sentry/core"
import { restoreRetry, transition, type CloudState, type CloudTier } from "@exp/domain-contract/cloud-device"
import { db } from "@/db/connection"
import { cliInstallTokens, cloudDeviceEvents, cloudDevices, cloudHostCommands, cloudHosts, cloudImages } from "@/db/schema"
import { mintCloudInstallToken } from "@/lib/auth/cli-install-token"
import { cloudDiskKeySlot, openSecret, sealSecret } from "@/lib/emcp/vault"
import { deletionRecorded, noteReportedCopies, planDeletions, recordDeviceDeletionInTx, settleDeletion } from "./deletions"
import {
  CloudHostHub,
  COMMAND_TIMEOUT_MS,
  LONG_COMMANDS,
  type ClaimedCommand,
  type CommandRequest,
  type HubStore,
  type PendingCommand,
  type StaleVm,
} from "./hub"
import { COMMANDS_CHANNEL, listenCommands } from "./listen"
import { envServerSigner, type HostCommandBody, type ResultFrame, type VmState } from "./protocol"
import {
  deviceName,
  reconcile,
  type DevicePatch,
  type DeviceView,
  type FailedRestore,
  type HostView,
  type PendingEvent,
  type PlannedCommand,
  type ReconcileOutput,
} from "./reconcile"

// The pool or a transaction (a host's result is applied in one).
type Db = Omit<typeof db, `$client`>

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
  // A deleted device's copy, or one of a deleted account's device: recorded
  // for this host too, and the tick sends the delete.
  const leaving = await noteReportedCopies(database, hostId, {
    deleted: rows.filter((r) => r.state === `deleted`).map((r) => r.id),
    unknown: ids.filter((id) => !byId.has(id)),
  })
  const stale: StaleVm[] = []
  for (const vm of vms) {
    const row = byId.get(vm.vmId)
    if (row?.hostId === hostId || leaving.has(vm.vmId)) continue
    // A copy of a device that moved on (its host was lost and came back) is
    // stopped, never deleted: a host's delete wipes the device's backups too,
    // which the live copy needs.
    if (vm.state === `running`) stale.push({ vmId: vm.vmId, command: `suspend` })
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
      await database.update(cloudDevices).set({ vmState: next }).where(and(eq(cloudDevices.id, row.id), eq(cloudDevices.hostId, hostId)))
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
    createdAt: rowTime,
  })
  if (!next) return false
  const updated = await database
    .update(cloudDevices)
    .set({ state: next, ...extra })
    .where(and(eq(cloudDevices.id, deviceId), eq(cloudDevices.state, row.state)))
    .returning({ id: cloudDevices.id })
  return updated.length > 0
}

/** Inside a result's transaction `now()` is the transaction's start, the
 *  same for each of its rows: the wall clock keeps them in write order. */
const rowTime = sql`clock_timestamp()`

async function hostEvent(database: Db, deviceId: string, name: string, detail: Record<string, unknown>) {
  if (!UUID.test(deviceId)) return
  // Best effort: its own savepoint, so a failed row never undoes the result.
  await database
    .transaction((sp) =>
      sp.insert(cloudDeviceEvents).values({ cloudDeviceId: deviceId, kind: `host`, name, detail, handledAt: new Date(), createdAt: rowTime })
    )
    .catch((err: unknown) => console.warn(`[cloud] host event ${name} for ${deviceId} not written`, err))
}

/** A failed command keeps the device's next one back this long. */
export const RETRY_AFTER_FAILURE_MS = 10 * 60_000

/** Settle the open commands matching `where` without a result. */
async function settleOpen(database: Db, where: ReturnType<typeof and>, now: Date, error: string) {
  const rows = await database
    .update(cloudHostCommands)
    .set({ handledAt: now, ok: false, error })
    .where(and(isNull(cloudHostCommands.handledAt), where))
    .returning({ deviceId: cloudHostCommands.deviceId, type: cloudHostCommands.type })
  // A sessionBusy that never arrived is sent again.
  const busy = rows.filter((r) => r.type === `sessionBusy`).map((r) => r.deviceId)
  if (busy.length > 0) await database.update(cloudDevices).set({ busySent: null }).where(inArray(cloudDevices.id, busy))
  return rows.length
}

const pendingOf = (row: typeof cloudHostCommands.$inferSelect): PendingCommand => ({
  cmdId: row.id,
  hostId: row.hostId,
  deviceId: row.deviceId,
  type: row.type as PendingCommand[`type`],
  meta: row.meta,
  stale: row.stale,
})

/** cloud-device.json `restoreRetry`: a host-lost device's restore failed.
 *  It retries on whichever host has room after the backoff; once its third
 *  retry failed too the device is `failed` (an event row + an alert). */
async function restoreFailed(database: Db, pending: PendingCommand, error: string, now: Date): Promise<void> {
  const id = pending.deviceId
  const [row] = await database
    .update(cloudDevices)
    .set({
      restoreFailures: sql`${cloudDevices.restoreFailures} + 1`,
      hostId: null,
      vmState: null,
      // Still to restore, whatever a pass made of the host's older copy
      // meanwhile: "nothing to restore" would clear the backups' key.
      restorePending: true,
    })
    .where(and(eq(cloudDevices.id, id), eq(cloudDevices.hostId, pending.hostId)))
    .returning({ failures: cloudDevices.restoreFailures })
  if (!row) return
  const verdict = restoreRetry(row.failures)
  if (verdict.verdict === `retry`) {
    const retryAt = new Date(now.getTime() + verdict.afterMinutes * 60_000)
    await database.update(cloudDevices).set({ retryAt }).where(eq(cloudDevices.id, id))
    await hostEvent(database, id, `restoreBackupFailed`, {
      hostId: pending.hostId,
      error,
      failures: row.failures,
      retryAt: retryAt.toISOString(),
    })
    return
  }
  await hostEvent(database, id, `restoreBackupFailed`, { hostId: pending.hostId, error, failures: row.failures })
  await systemEvent(database, id, `restoreFailed`, { hostId: pending.hostId, error, failures: row.failures }, { retryAt: null })
  alertRestoreFailed({ deviceId: id, hostId: pending.hostId, failures: row.failures, error })
}

function alertRestoreFailed(failed: FailedRestore): void {
  console.error(`[cloud] device ${failed.deviceId}: restore failed ${failed.failures} times (${failed.error}): failed`)
  captureMessage(`cloud device restore failed`, {
    level: `error`,
    fingerprint: [`cloud-restore-failed`, failed.deviceId],
    extra: failed,
  })
}

async function applyResult(database: Db, pending: PendingCommand, frame: ResultFrame, now: Date): Promise<void> {
  const id = pending.deviceId
  const own = and(eq(cloudDevices.id, id), eq(cloudDevices.hostId, pending.hostId))
  // The host answered a reset, done or failed: its request is handled. (Lost
  // without an answer it stays open, and the next pass sends it again.)
  if (pending.type === `reset` && typeof pending.meta?.eventId === `string`) {
    await database.update(cloudDeviceEvents).set({ handledAt: now }).where(eq(cloudDeviceEvents.id, pending.meta.eventId))
  }
  if (!frame.ok) {
    const error = frame.error ?? `unknown error`
    if (pending.type === `backup` && error.startsWith(`deferred:`)) {
      await database.update(cloudDevices).set({ backupDeferred: true }).where(own)
      return
    }
    if (pending.type === `restoreBackup`) return restoreFailed(database, pending, error, now)
    await hostEvent(database, id, `${pending.type}Failed`, { hostId: pending.hostId, error })
    // Nothing new for the device for a while (the reducer waits).
    await database
      .update(cloudDevices)
      .set({ retryAt: new Date(now.getTime() + RETRY_AFTER_FAILURE_MS) })
      .where(eq(cloudDevices.id, id))
    if (pending.type === `create` && /exists/.test(error)) return
    if (pending.type === `create` || pending.type === `reset`) {
      await systemEvent(database, id, `failed`, { hostId: pending.hostId, error })
    }
    return
  }
  await database
    .update(cloudDevices)
    .set({ retryAt: null })
    .where(and(eq(cloudDevices.id, id), isNotNull(cloudDevices.retryAt)))
  const vmState = frame.state
  switch (pending.type) {
    case `create`:
    case `reset`:
    case `restoreBackup`: {
      await database
        .update(cloudDevices)
        .set({ vmState, lastActiveAt: now, ...(pending.type === `restoreBackup` ? { restorePending: false, restoreFailures: 0 } : {}) })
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
}

/** A host's result: settles its row (only one this process claimed) and
 *  applies it; null = not ours or already settled. */
async function settleResult(database: Db, hostId: string, processId: string, frame: ResultFrame, now: Date): Promise<PendingCommand | null> {
  const [row] = await database
    .update(cloudHostCommands)
    .set({ handledAt: now, ok: frame.ok, error: frame.error })
    .where(
      and(
        eq(cloudHostCommands.id, frame.cmdId),
        eq(cloudHostCommands.hostId, hostId),
        eq(cloudHostCommands.claimedBy, processId),
        isNull(cloudHostCommands.handledAt)
      )
    )
    .returning()
  if (!row) return null
  const pending = pendingOf(row)
  if (pending.type === `sessionBusy`) {
    if (!frame.ok) await database.update(cloudDevices).set({ busySent: null }).where(eq(cloudDevices.id, pending.deviceId))
    return pending
  }
  if (pending.type === `delete`) {
    await settleDeletion(database, pending, frame, now)
    return pending
  }
  // A stale copy (a VM that moved away while its host was lost): nothing of
  // the device's to write.
  if (pending.stale) return pending
  await applyResult(database, pending, frame, now)
  return pending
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
    async hello(hostId, frame, now, processId) {
      await database
        .update(cloudHosts)
        .set({ capacity: frame.capacity, version: frame.version, lastSeenAt: now, connectedTo: processId })
        .where(eq(cloudHosts.id, hostId))
      // What the host has now, BEFORE its lost commands are settled: a pass
      // never judges a lost command by what the host said before it.
      await applyVmStates(database, hostId, frame.vms)
      // An older connection's claimed commands never get their result.
      await settleOpen(database, and(eq(cloudHostCommands.hostId, hostId), isNotNull(cloudHostCommands.claimedBy)), now, `reconnected`)
      // The new connection hears every VM's sessionBusy again.
      await database.update(cloudDevices).set({ busySent: null }).where(eq(cloudDevices.hostId, hostId))
      return staleVms(database, hostId, frame.vms)
    },
    async disconnect(hostId, processId, now) {
      await settleOpen(database, and(eq(cloudHostCommands.hostId, hostId), eq(cloudHostCommands.claimedBy, processId)), now, `disconnected`)
      await database
        .update(cloudHosts)
        .set({ connectedTo: null })
        .where(and(eq(cloudHosts.id, hostId), eq(cloudHosts.connectedTo, processId)))
    },
    async enqueue(commands, now) {
      let queued = 0
      const hosts = new Set<string>()
      for (const c of commands) {
        if (!UUID.test(c.deviceId)) continue
        // A duplicate of an open command (another process's pass) is dropped.
        const rows = await database
          .insert(cloudHostCommands)
          .values({ hostId: c.hostId, deviceId: c.deviceId, type: c.type, meta: c.meta ?? null, stale: c.stale ?? false, createdAt: now })
          .onConflictDoNothing()
          .returning({ id: cloudHostCommands.id })
        if (rows.length === 0) continue
        queued += 1
        hosts.add(c.hostId)
        if (c.type === `sessionBusy`) {
          await database.update(cloudDevices).set({ busySent: c.meta?.busy === true }).where(eq(cloudDevices.id, c.deviceId))
        }
      }
      for (const hostId of hosts) await database.execute(sql`SELECT pg_notify(${COMMANDS_CHANNEL}, ${hostId})`)
      return queued
    },
    async claim(hostIds, processId, now) {
      if (hostIds.length === 0) return []
      const open = database
        .select({ id: cloudHostCommands.id })
        .from(cloudHostCommands)
        .where(
          and(
            inArray(cloudHostCommands.hostId, hostIds),
            isNull(cloudHostCommands.handledAt),
            isNull(cloudHostCommands.claimedBy)
          )
        )
        .orderBy(asc(cloudHostCommands.createdAt))
        .limit(100)
        .for(`update`, { skipLocked: true })
      const rows = await database
        .update(cloudHostCommands)
        .set({ claimedBy: processId, claimedAt: now })
        .where(inArray(cloudHostCommands.id, open))
        .returning()
      rows.sort((a, b) => a.createdAt.getTime() - b.createdAt.getTime() || a.id.localeCompare(b.id))
      const claimed: ClaimedCommand[] = []
      for (const row of rows) {
        const pending = pendingOf(row)
        const body = await commandBody(database, pending, now).catch((err: unknown) => {
          console.error(`[cloud] ${pending.type} of ${pending.deviceId} not built`, err)
          return null
        })
        if (body) claimed.push({ ...pending, body })
        else await settleOpen(database, eq(cloudHostCommands.id, row.id), now, `undeliverable`)
      }
      return claimed
    },
    async seen(hostId, now) {
      await database.update(cloudHosts).set({ lastSeenAt: now }).where(eq(cloudHosts.id, hostId))
    },
    async meters(hostId, processId, reports, now) {
      await database
        .update(cloudHosts)
        .set({ lastSeenAt: now, connectedTo: sql`coalesce(${cloudHosts.connectedTo}, ${processId})` })
        .where(eq(cloudHosts.id, hostId))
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
    async result(hostId, processId, frame, now) {
      if (!UUID.test(frame.cmdId)) return null
      // ONE transaction: the settled row and everything the result writes
      // (the device's columns, its event rows, a restore's backoff) land
      // together. Apart, another process's pass between them saw a device
      // with no open command and no backoff yet (a failed restore placed
      // again at once), and a reader saw the backup time without its event.
      return database.transaction((tx) => settleResult(tx, hostId, processId, frame, now))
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

function signerFromEnv() {
  try {
    return envServerSigner()
  } catch (err) {
    console.error(`[cloud] ${String(err)}: hosts are refused`)
    return null
  }
}

/** The process's hub (one per process, also across bundle chunks). */
export function cloudHub(): CloudHostHub {
  const g = globalThis as Global
  g[HUB] ??= new CloudHostHub(sqlHubStore(), {
    signer: signerFromEnv(),
    listen: (onHost) => listenCommands(onHost),
    onChange: () => kickCloudScheduler(),
  })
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
export type CloudScope = { userIds: readonly string[]; deletedDeviceIds?: readonly string[] }

/** An open command nobody claimed for this long is dropped (its host is
 *  connected nowhere; the level rule asks again). */
export const UNCLAIMED_MS = 2 * 60_000
/** Settled command rows are kept this long (the audit trail). */
export const COMMAND_RETENTION_MS = 7 * 24 * 60 * 60_000

/** Settle the commands past their time; prune old settled rows. */
async function expireCommands(database: Db, now: Date): Promise<void> {
  const at = (ms: number) => new Date(now.getTime() - ms)
  await settleOpen(database, and(isNull(cloudHostCommands.claimedBy), lt(cloudHostCommands.createdAt, at(UNCLAIMED_MS))), now, `unclaimed`)
  const long = [...LONG_COMMANDS]
  await settleOpen(
    database,
    and(
      isNotNull(cloudHostCommands.claimedAt),
      or(
        and(inArray(cloudHostCommands.type, long), lt(cloudHostCommands.claimedAt, at(COMMAND_TIMEOUT_MS.long))),
        and(sql`${cloudHostCommands.type} NOT IN ${long}`, lt(cloudHostCommands.claimedAt, at(COMMAND_TIMEOUT_MS.default)))
      )
    ),
    now,
    `timeout`
  )
  await database.delete(cloudHostCommands).where(lt(cloudHostCommands.handledAt, at(COMMAND_RETENTION_MS)))
}

async function loadSnapshot(database: Db, now: Date, scope?: CloudScope) {
  const mine = scope ? inArray(cloudDevices.userId, [...scope.userIds]) : undefined
  const hostRows = await database.select().from(cloudHosts).where(ne(cloudHosts.status, `disabled`))
  const hosts: HostView[] = hostRows.map((h) => ({
    id: h.id,
    name: h.name,
    capacity: h.capacity,
    maxVms: h.maxVms,
    status: h.status,
    lastSeenAt: h.lastSeenAt,
    connected: h.connectedTo !== null,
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
    restoreFailures: d.restoreFailures,
    lastBackupAt: d.lastBackupAt,
    backupDeferred: d.backupDeferred,
    busySessions: busyBy.get(d.id)?.busy ?? 0,
    lastTurnAt: busyBy.get(d.id)?.lastTurn ?? null,
    createdAt: d.createdAt,
  }))
  // What is in flight: the open command rows (any process's).
  const open = await database
    .select({ deviceId: cloudHostCommands.deviceId, type: cloudHostCommands.type })
    .from(cloudHostCommands)
    .where(and(isNull(cloudHostCommands.handledAt), eq(cloudHostCommands.stale, false), ne(cloudHostCommands.type, `sessionBusy`)))
  const inflight = new Set(open.filter((c) => c.type !== `backup`).map((c) => c.deviceId))
  const backingUp = new Set(open.filter((c) => c.type === `backup`).map((c) => c.deviceId))
  const retryAfter = new Map(rows.filter((d) => d.retryAt).map((d) => [d.id, d.retryAt!]))
  return {
    input: { now, hosts, devices, events: events as PendingEvent[], inflight, backingUp, retryAfter },
    rows: new Map(rows.map((d) => [d.id, d])),
  }
}

function patchColumns(patch: DevicePatch): Partial<typeof cloudDevices.$inferInsert> {
  const { diskKey, ...rest } = patch
  return { ...rest, ...(diskKey === null ? { diskKeyCiphertext: null } : {}) }
}

/** A reset whose answer was lost, but whose new guest has signed in: it ran,
 *  and the new disk may be in use already, so its request is handled. The
 *  proof is the install token: one made for the request (a mint removes the
 *  device's older ones) and redeemed. */
async function handleRanResets(database: Db, now: Date, which?: ReturnType<typeof and>): Promise<void> {
  await database
    .update(cloudDeviceEvents)
    .set({ handledAt: now })
    .where(
      and(
        eq(cloudDeviceEvents.kind, `action`),
        inArray(cloudDeviceEvents.name, [`reset`, `restart`]),
        isNull(cloudDeviceEvents.handledAt),
        exists(
          database
            .select({ id: cliInstallTokens.id })
            .from(cliInstallTokens)
            .where(
              and(
                eq(cliInstallTokens.cloudDeviceId, cloudDeviceEvents.cloudDeviceId),
                isNotNull(cliInstallTokens.usedAt),
                gte(cliInstallTokens.createdAt, cloudDeviceEvents.createdAt)
              )
            )
        ),
        which
      )
    )
}

/** Whether the request a reset answers is still open. */
async function resetWanted(database: Db, eventId: string): Promise<boolean> {
  const [open] = await database
    .select({ id: cloudDeviceEvents.id })
    .from(cloudDeviceEvents)
    .where(and(eq(cloudDeviceEvents.id, eventId), isNull(cloudDeviceEvents.handledAt)))
  return open !== undefined
}

/** Write the reducer's output; the devices whose write lost a race (a
 *  person acted meanwhile, another process's pass placed it) are returned
 *  so their commands are not sent. */
async function writeOutput(database: Db, out: ReconcileOutput, read: Map<string, DeviceView>): Promise<Set<string>> {
  const raced = new Set<string>()
  await database.transaction(async (tx) => {
    for (const [id, patch] of out.patches) {
      const was = read.get(id)!
      const updated = await tx
        .update(cloudDevices)
        .set(patchColumns(patch))
        .where(
          and(
            eq(cloudDevices.id, id),
            eq(cloudDevices.state, was.state),
            sql`${cloudDevices.hostId} IS NOT DISTINCT FROM ${was.hostId}`,
            // (JS dates are milliseconds, the column microseconds)
            sql`date_trunc('milliseconds', ${cloudDevices.periodStart}) = ${was.periodStart}`
          )
        )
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
      for (const id of out.deletions) await recordDeviceDeletionInTx(tx, id)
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

/** Check what a planned command needs before it is queued (an image, a
 *  disk key to restore with); its `meta`, or null = not now. */
async function prepare(
  database: Db,
  plan: PlannedCommand,
  row: typeof cloudDevices.$inferSelect
): Promise<Record<string, unknown> | null> {
  const needsImage = plan.type === `create` || plan.type === `reset` || plan.type === `resume` || plan.type === `restoreBackup`
  if (needsImage) {
    const image = row.imageVersion ?? (await defaultImage(database))
    if (!image) {
      console.warn(`[cloud] no guest image for ${row.id}: ${plan.type} waits`)
      return null
    }
    if (!row.imageVersion) await database.update(cloudDevices).set({ imageVersion: image }).where(eq(cloudDevices.id, row.id))
  }
  if (plan.type === `restoreBackup` && !(await storedDiskKey(database, row.id))) {
    // No key, no backup to open: the next tick resets it.
    await database.update(cloudDevices).set({ restorePending: false, lastBackupAt: null, hostId: null }).where(eq(cloudDevices.id, row.id))
    return null
  }
  if (plan.type === `reset`) {
    // Answered since the snapshot was read: a finished reset never runs twice.
    return (await resetWanted(database, plan.eventId)) ? { eventId: plan.eventId } : null
  }
  if (plan.type === `newPeriod`) return { periodStart: row.periodStart.toISOString() }
  return {}
}

/** A claimed command's body, its secrets filled in (by the process that
 *  sends it, never stored); null = it cannot go out (dropped). */
async function commandBody(database: Db, cmd: PendingCommand, now: Date): Promise<HostCommandBody | null> {
  const vmId = cmd.deviceId
  if (cmd.type === `sessionBusy`) return { type: `sessionBusy`, vmId, busy: cmd.meta?.busy === true }
  if (cmd.type === `suspend`) return { type: `suspend`, vmId }
  const [row] = await database.select().from(cloudDevices).where(eq(cloudDevices.id, vmId))
  if (cmd.type === `delete`) {
    // Asked again right before it goes out: the device is deleted, or its
    // account's deletion is recorded. Merely unknown is not enough.
    const meant = row ? row.state === `deleted` : await deletionRecorded(database, vmId)
    return meant ? { type: `delete`, vmId } : null
  }
  if (cmd.stale) return null
  // Deleted since it was queued: nothing comes back to life.
  if (!row || row.state === `deleted`) return null
  const tier = row.tier as CloudTier
  const image = row.imageVersion ?? (await defaultImage(database))
  switch (cmd.type) {
    case `create`: {
      if (!image) return null
      const diskKeyHex = await diskKey(database, vmId, false)
      const { token } = await mintCloudInstallToken(database, row.userId, vmId, now)
      return { type: `create`, vmId, tier, imageVersion: image, deviceName: deviceName(tier), installToken: token, diskKey: diskKeyHex }
    }
    case `reset`: {
      if (!image) return null
      // Asked again right before it goes out: the lost one may have run.
      const eventId = cmd.meta?.eventId
      if (typeof eventId === `string`) {
        await handleRanResets(database, now, eq(cloudDeviceEvents.cloudDeviceId, vmId))
        if (!(await resetWanted(database, eventId))) return null
      }
      // A new disk under a new key; the guest signs in again.
      const diskKeyHex = await diskKey(database, vmId, true)
      const { token } = await mintCloudInstallToken(database, row.userId, vmId, now)
      return { type: `reset`, vmId, imageVersion: image, installToken: token, diskKey: diskKeyHex }
    }
    case `restoreBackup`: {
      const diskKeyHex = await storedDiskKey(database, vmId)
      if (!image || !diskKeyHex) return null
      return { type: `restoreBackup`, vmId, tier, imageVersion: image, deviceName: deviceName(tier), diskKey: diskKeyHex }
    }
    case `resume`:
      if (!image) return null
      return { type: `resume`, vmId, imageVersion: image, diskKey: (await storedDiskKey(database, vmId)) ?? `` }
    case `backup`:
      return { type: `backup`, vmId, diskKey: (await storedDiskKey(database, vmId)) ?? `` }
    case `newPeriod`:
      return { type: `newPeriod`, vmId }
    default:
      return null
  }
}

let alerting = false
const lostLogged = new Set<string>()

export type CloudTickResult = { commands: number; patched: number; lostHosts: number; fleetRam: number }

/** One reconcile pass (the watchdog's minute, or a kick), in any process:
 *  its commands are queued for whichever process holds the host. */
export async function reconcileCloud(
  now: Date = new Date(),
  database: Db = db,
  hub: CloudHostHub = cloudHub(),
  scope?: CloudScope
): Promise<CloudTickResult> {
  await expireCommands(database, now)
  await handleRanResets(
    database,
    now,
    scope
      ? inArray(
          cloudDeviceEvents.cloudDeviceId,
          database.select({ id: cloudDevices.id }).from(cloudDevices).where(inArray(cloudDevices.userId, [...scope.userIds]))
        )
      : undefined
  )
  // ONE moment of the database: a result that lands between two reads would
  // show a device as it was before it, with no command in flight any more.
  const { input, rows } = await database.transaction((tx) => loadSnapshot(tx, now, scope), {
    isolationLevel: `repeatable read`,
    accessMode: `read only`,
  })
  if (input.devices.length === 0 && input.hosts.length === 0) return { commands: 0, patched: 0, lostHosts: 0, fleetRam: 0 }
  const out = reconcile(input)
  const raced = await writeOutput(database, out, new Map(input.devices.map((d) => [d.id, d])))
  for (const failed of out.restoresFailed) if (!raced.has(failed.deviceId)) alertRestoreFailed(failed)
  const requests: CommandRequest[] = []
  for (const plan of out.commands) {
    if (raced.has(plan.deviceId)) continue
    const [row] = await database.select().from(cloudDevices).where(eq(cloudDevices.id, plan.deviceId))
    if (!row) continue
    const meta = await prepare(database, plan, row).catch((err: unknown) => {
      console.error(`[cloud] ${plan.type} of ${plan.deviceId} failed`, err)
      return null
    })
    if (meta) requests.push({ hostId: plan.hostId, deviceId: plan.deviceId, type: plan.type, meta })
  }
  // #EXP-2367: each VM's host hears whether a session of it is busy (on a
  // change, and once after every connect: `busy_sent` null).
  const connected = new Set(input.hosts.filter((h) => h.connected).map((h) => h.id))
  for (const d of input.devices) {
    if (raced.has(d.id) || d.state === `deleted`) continue
    const hostId = out.patches.get(d.id)?.hostId ?? d.hostId
    const busy = d.busySessions > 0
    if (hostId && connected.has(hostId) && rows.get(d.id)?.busySent !== busy) {
      requests.push({ hostId, deviceId: d.id, type: `sessionBusy`, meta: { busy } })
    }
  }
  let sent = await hub.enqueue(requests)
  // After everybody's own commands, and on its own: they never wait for a
  // clean-up that fails (their events are handled already); the next pass
  // plans it again.
  try {
    const deletions = await planDeletions(database, now, input.hosts, scope ? [...(scope.deletedDeviceIds ?? []), ...out.deletions] : undefined)
    sent += await hub.enqueue(deletions)
  } catch (err) {
    console.error(`[cloud] deletions of closed accounts not planned`, err)
    captureException(err, { fingerprint: [`cloud-device-deletion`, `plan`] })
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
  // A deployment without the server key has no host to command (and a
  // test process without hosts nothing to reconcile).
  if (!process.env.CLOUD_HOST_SIGNING_KEY && cloudHub().connectedHosts().length === 0) return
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
