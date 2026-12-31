// Cloud device clean-up, when a person deletes the device or their account.
// `cloud_devices` goes with its person's `users` row, so what is still to do
// is written down first, in the SAME transaction (`cloud_device_deletions`: a
// VM id and a host, no person), and worked off by the scheduler: the host's `delete` (the VM, its disk and
// its backups) goes out while the host is connected and is repeated until the
// host confirms it; only then does the row go.
//
// NEVER BY ABSENCE: a VM the server doesn't know may be somebody's (a
// restored database, a host pointed at the wrong server). Only a recorded
// deletion deletes it, and never while a live `cloud_devices` row has its id.
//
// WHICH HOSTS: the one it is on and every one it was ever placed on (a lost
// host that comes back still has its copy), plus one row without a host for
// the backups: any host wipes those, also when the device's own never returns.
import { and, asc, eq, inArray, isNull, or, sql, type SQL } from "drizzle-orm"
import { captureMessage } from "@sentry/core"
import type { db } from "@/db/connection"
import { cloudDeviceDeletions, cloudDevices, cloudHostCommands, cloudRetiredDiskKeys, users } from "@/db/schema"
import type { CommandRequest, PendingCommand } from "./hub"
import type { ResultFrame } from "./protocol"
import { hostLost, type HostView } from "./reconcile"

// The pool or a transaction.
type Db = Omit<typeof db, `$client`>

/** A refused delete is tried again after 10 min, 20, 40 … at most a day. */
export function deletionBackoffMs(attempts: number): number {
  return Math.min(10 * 60_000 * 2 ** Math.max(0, attempts - 1), 24 * 60 * 60_000)
}
/** Not confirmed for this long: the operator hears of it (once per process). */
export const DELETION_OVERDUE_MS = 7 * 24 * 60 * 60_000

/** Record what is left to delete of a person's cloud devices. Inside the
 *  transaction that deletes the `users` row, right before it. */
export async function recordCloudDeviceDeletionsInTx(tx: Db, userId: string): Promise<void> {
  // Until the commit no device can be created for them (its FK waits for the
  // users row) and the scheduler places none (its patch waits for the device
  // row, then finds none), so what is read here is all there is.
  await tx.select({ id: users.id }).from(users).where(eq(users.id, userId)).for(`update`)
  await tx.select({ id: cloudDevices.id }).from(cloudDevices).where(eq(cloudDevices.userId, userId)).for(`update`)
  // A `deleted` device counts too: its host may not have confirmed yet.
  await record(tx, sql`d.user_id = ${userId}`)
}

/** The same for one device its person deleted, in the transaction that marks
 *  their request handled (so it is never lost in between). */
export async function recordDeviceDeletionInTx(tx: Db, deviceId: string): Promise<void> {
  await record(tx, sql`d.id = ${deviceId} AND d.state = 'deleted'`)
}

async function record(tx: Db, which: SQL): Promise<void> {
  await tx.execute(sql`
    INSERT INTO cloud_device_deletions (device_id, host_id)
    SELECT d.id, h.id
    FROM cloud_devices d
    JOIN cloud_hosts h ON h.id = d.host_id
      OR EXISTS (SELECT 1 FROM cloud_host_commands c WHERE c.device_id = d.id AND c.host_id = h.id)
      OR EXISTS (
        SELECT 1 FROM cloud_device_events e
        WHERE e.cloud_device_id = d.id AND h.id::text IN (e.detail->>'hostId', e.detail->>'hostLost')
      )
    WHERE ${which}
    ON CONFLICT DO NOTHING`)
  // The backups. Only a device no host ever saw has none.
  await tx.execute(sql`
    INSERT INTO cloud_device_deletions (device_id)
    SELECT d.id
    FROM cloud_devices d
    WHERE ${which}
      AND (d.last_backup_at IS NOT NULL
        OR d.disk_key_ciphertext IS NOT NULL
        OR EXISTS (SELECT 1 FROM cloud_retired_disk_keys k WHERE k.device_id = d.id)
        OR EXISTS (SELECT 1 FROM cloud_device_deletions x WHERE x.device_id = d.id)
        OR EXISTS (
          SELECT 1 FROM cloud_device_events e
          WHERE e.cloud_device_id = d.id AND coalesce(e.detail->>'hostId', e.detail->>'hostLost') IS NOT NULL
        ))
    ON CONFLICT DO NOTHING`)
}

/** Whether the deletion of this device is recorded. */
export async function deletionRecorded(database: Db, deviceId: string): Promise<boolean> {
  const [row] = await database
    .select({ id: cloudDeviceDeletions.id })
    .from(cloudDeviceDeletions)
    .where(eq(cloudDeviceDeletions.deviceId, deviceId))
    .limit(1)
  return row !== undefined
}

/** A host reports VMs that are to go: those of a `deleted` device, and those
 *  without a device whose deletion is recorded. Each gets a row for this host
 *  too (a copy the history didn't name). Returns them. */
export async function noteReportedCopies(
  database: Db,
  hostId: string,
  vms: { deleted: string[]; unknown: string[] }
): Promise<Set<string>> {
  const recorded =
    vms.unknown.length === 0
      ? []
      : await database
          .selectDistinct({ deviceId: cloudDeviceDeletions.deviceId })
          .from(cloudDeviceDeletions)
          .where(inArray(cloudDeviceDeletions.deviceId, vms.unknown))
  const ids = [...vms.deleted, ...recorded.map((r) => r.deviceId)]
  if (ids.length > 0) {
    await database
      .insert(cloudDeviceDeletions)
      .values(ids.map((deviceId) => ({ deviceId, hostId })))
      .onConflictDoNothing()
  }
  return new Set(ids)
}

const reported = new Set<string>()
function reportOnce(key: string, message: string, deviceId: string) {
  if (reported.has(key)) return
  reported.add(key)
  console.error(`[cloud] device ${deviceId}: ${message}`)
  captureMessage(`cloud device clean-up: ${message}`, { level: `error`, fingerprint: [`cloud-device-deletion`, key], extra: { deviceId } })
}

/** The deletes due now, for the hosts that can take them. `only` = these
 *  devices (tests share the database). */
export async function planDeletions(
  database: Db,
  now: Date,
  hosts: readonly HostView[],
  only?: readonly string[]
): Promise<CommandRequest[]> {
  if (only?.length === 0) return []
  const all = await database
    .select()
    .from(cloudDeviceDeletions)
    .where(only ? inArray(cloudDeviceDeletions.deviceId, [...only]) : undefined)
    .orderBy(asc(cloudDeviceDeletions.createdAt), asc(cloudDeviceDeletions.id))
  if (all.length === 0) return []
  const ids = [...new Set(all.map((r) => r.deviceId))]
  // The id has a device again (a restored database): it is somebody's.
  const alive = new Set(
    (
      await database
        .select({ id: cloudDevices.id })
        .from(cloudDevices)
        .where(and(inArray(cloudDevices.id, ids), sql`${cloudDevices.state} <> 'deleted'`))
    ).map((r) => r.id)
  )
  // A host still working on the device finishes first: a create or a restore
  // must not land after its delete.
  const open = await database
    .select({ deviceId: cloudHostCommands.deviceId, hostId: cloudHostCommands.hostId })
    .from(cloudHostCommands)
    .where(and(isNull(cloudHostCommands.handledAt), inArray(cloudHostCommands.deviceId, ids)))
  const working = new Set(open.map((c) => c.deviceId))
  const workingOn = new Set(open.map((c) => `${c.hostId} ${c.deviceId}`))
  const reachable = hosts.filter((h) => h.connected && !hostLost(h, now)).map((h) => h.id).sort()
  const due = (row: (typeof all)[number]) => !row.retryAt || row.retryAt <= now

  const requests: CommandRequest[] = []
  for (const deviceId of ids) {
    const rows = all.filter((r) => r.deviceId === deviceId)
    if (alive.has(deviceId)) {
      reportOnce(`alive ${deviceId}`, `a recorded deletion names a device that exists; nothing is deleted`, deviceId)
      continue
    }
    if (rows.some((r) => now.getTime() - r.createdAt.getTime() > DELETION_OVERDUE_MS)) {
      reportOnce(`overdue ${deviceId}`, `not confirmed by its host for over a week`, deviceId)
    }
    const send = (hostId: string) => requests.push({ hostId, deviceId, type: `delete`, stale: true })
    const own = rows.filter((r) => r.hostId && due(r) && reachable.includes(r.hostId) && !workingOn.has(`${r.hostId} ${deviceId}`))
    for (const row of own) send(row.hostId!)
    // A host's delete wipes the backups with the disk: on their own only
    // when no such delete is on its way, through a host that has no copy to
    // delete. Another one after each refusal.
    const backups = rows.find((r) => !r.hostId)
    const others = reachable.filter((id) => !rows.some((r) => r.hostId === id))
    if (backups && due(backups) && own.length === 0 && !working.has(deviceId) && others.length > 0) {
      send(others[backups.attempts % others.length]!)
    }
  }
  return requests
}

/** A host's answer to a delete, in the result's transaction: confirmed =
 *  this host's row and the backups' go, and a deleted device lets go of its
 *  host and its keys. */
export async function settleDeletion(database: Db, pending: PendingCommand, frame: ResultFrame, now: Date): Promise<void> {
  const ofDevice = eq(cloudDeviceDeletions.deviceId, pending.deviceId)
  const here = eq(cloudDeviceDeletions.hostId, pending.hostId)
  const backups = isNull(cloudDeviceDeletions.hostId)
  if (frame.ok) {
    await database.delete(cloudDeviceDeletions).where(and(ofDevice, or(here, backups)))
    const [gone] = await database
      .update(cloudDevices)
      .set({ hostId: null, vmState: null, diskKeyCiphertext: null })
      .where(and(eq(cloudDevices.id, pending.deviceId), eq(cloudDevices.state, `deleted`)))
      .returning({ id: cloudDevices.id })
    if (gone) await database.delete(cloudRetiredDiskKeys).where(eq(cloudRetiredDiskKeys.deviceId, gone.id))
    return
  }
  const error = (frame.error ?? `unknown error`).slice(0, 500)
  // A host without backups that doesn't have the VM: its disk is gone, about
  // the backups it can say nothing.
  if (error.startsWith(`unknown vm`)) await database.delete(cloudDeviceDeletions).where(and(ofDevice, here))
  const rows = await database.select().from(cloudDeviceDeletions).where(and(ofDevice, or(here, backups)))
  const refused = rows.find((r) => r.hostId) ?? rows[0]
  if (!refused) return
  const attempts = refused.attempts + 1
  await database
    .update(cloudDeviceDeletions)
    .set({ attempts, lastError: error, retryAt: new Date(now.getTime() + deletionBackoffMs(attempts)) })
    .where(eq(cloudDeviceDeletions.id, refused.id))
}
