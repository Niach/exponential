// A cloud device's disk key: it opens the disk, and the backups' password is
// derived from it. It lives sealed in the vault (`cloud_devices.
// disk_key_ciphertext`, `cloudDiskKeySlot`).
//
// THREE ANSWERS, never two: `none` (nothing is stored), `unreadable` (a value
// is stored that the server's vault key does not open) and `ok`. Only `none`
// may lead to a new key; `unreadable` stops whatever wanted the key, writes
// nothing and tells the operator.
//
// A KEY OUTLIVES ITS DISK: only a host's reset replaces a key. The replaced
// one moves to `cloud_retired_disk_keys` in the same transaction and stays
// there until a host confirmed that the disk and the backups it opens are
// gone (or the device goes). A host lost before it confirmed: the backups
// have the older key, if they are still there, so it is the device's again
// (`keyOfBackups`), and the newer one is kept; unless the newer one opened the
// disk or a backup since (`settleRetiredKeys`). A disk that is merely out of
// reach (its host was lost, nothing to restore) keeps its key: the device's
// next disk uses the same one, so the older disk and backups still open.
import { randomBytes } from "node:crypto"
import { and, asc, eq, isNotNull, isNull, sql } from "drizzle-orm"
import { captureMessage } from "@sentry/core"
import { db } from "@/db/connection"
import { cloudDevices, cloudRetiredDiskKeys } from "@/db/schema"
import { assertVaultConfigured, cloudDiskKeySlot, openSecret, sealSecret, VaultConfigError } from "@/lib/emcp/vault"

// The pool or a transaction.
type Db = Omit<typeof db, `$client`>

export type DiskKey = { kind: `none` } | { kind: `unreadable` } | { kind: `ok`; key: string }

/** A new LUKS key (32 random bytes, hex as the host takes it). */
export const newDiskKey = () => randomBytes(32).toString(`hex`)

/** What a stored value is. A retired key opens the same way: it is moved as
 *  it is, still sealed for its device's slot. */
export function openDiskKey(sealed: string | null | undefined, deviceId: string): DiskKey {
  if (!sealed) return { kind: `none` }
  let key: string | null = null
  try {
    key = openSecret(sealed, cloudDiskKeySlot(deviceId))
  } catch {
    // No usable vault configuration opens nothing.
  }
  return key ? { kind: `ok`, key } : { kind: `unreadable` }
}

export async function storedDiskKey(database: Db, deviceId: string): Promise<DiskKey> {
  const [row] = await database
    .select({ sealed: cloudDevices.diskKeyCiphertext })
    .from(cloudDevices)
    .where(eq(cloudDevices.id, deviceId))
  return openDiskKey(row?.sealed, deviceId)
}

/** Every stored key, in use or retired: how many there are and open. */
async function storedKeys(database: Db): Promise<{ stored: number; unreadable: number }> {
  const inUse = await database
    .select({ deviceId: cloudDevices.id, sealed: cloudDevices.diskKeyCiphertext })
    .from(cloudDevices)
    .where(isNotNull(cloudDevices.diskKeyCiphertext))
  const retired = await database
    .select({ deviceId: cloudRetiredDiskKeys.deviceId, sealed: cloudRetiredDiskKeys.ciphertext })
    .from(cloudRetiredDiskKeys)
  const all = [...inUse, ...retired]
  return { stored: all.length, unreadable: all.filter((k) => openDiskKey(k.sealed, k.deviceId).kind !== `ok`).length }
}

/** Whether the server may seal a new key: not while none of the stored ones
 *  opens. Its vault key is the wrong one then, and what it seals would not
 *  open once the right one is back. */
async function maySeal(database: Db): Promise<boolean> {
  const { stored, unreadable } = await storedKeys(database)
  if (stored === 0 || unreadable < stored) return true
  report(`vault`, `none of the ${stored} stored disk keys opens: no new one is made`)
  return false
}

/** A key that can't be used now; nothing was written. */
export class NoDiskKey extends Error {}

/** The key for a device's new disk: the stored one, or a new one when none
 *  is stored; `NoDiskKey` = stop. */
export async function ensureDiskKey(database: Db, deviceId: string): Promise<string> {
  return database.transaction(async (tx) => {
    const [row] = await tx
      .select({ sealed: cloudDevices.diskKeyCiphertext })
      .from(cloudDevices)
      .where(eq(cloudDevices.id, deviceId))
      .for(`update`)
    const stored = openDiskKey(row?.sealed, deviceId)
    if (stored.kind === `ok`) return stored.key
    if (stored.kind === `unreadable`) reportDiskKey(deviceId, `unreadable`)
    if (!row || stored.kind !== `none` || !(await maySeal(tx))) throw new NoDiskKey()
    return store(tx, deviceId)
  })
}

/** A new key for the reset of the device's disk on `hostId`; the one it
 *  replaces is retired. `NoDiskKey` = stop. */
export async function replaceDiskKey(database: Db, deviceId: string, hostId: string): Promise<string> {
  return database.transaction(async (tx) => {
    const [row] = await tx
      .select({ sealed: cloudDevices.diskKeyCiphertext })
      .from(cloudDevices)
      .where(eq(cloudDevices.id, deviceId))
      .for(`update`)
    const stored = openDiskKey(row?.sealed, deviceId)
    if (stored.kind === `unreadable`) reportDiskKey(deviceId, `unreadable`)
    if (!row || stored.kind === `unreadable` || (stored.kind === `none` && !(await maySeal(tx)))) throw new NoDiskKey()
    if (row.sealed) await tx.insert(cloudRetiredDiskKeys).values({ deviceId, hostId, ciphertext: row.sealed })
    return store(tx, deviceId)
  })
}

async function store(tx: Db, deviceId: string): Promise<string> {
  const key = newDiskKey()
  await tx
    .update(cloudDevices)
    .set({ diskKeyCiphertext: sealSecret(key, cloudDiskKeySlot(deviceId)) })
    .where(eq(cloudDevices.id, deviceId))
  return key
}

/** The device left its host. A reset the host never confirmed may not have
 *  run: the backups, if any are left, have the key from before the first such
 *  reset, and that is what the device goes on with. The newer one stays
 *  retired (the reset may have run: the host's disk has it then). */
export async function keyOfBackups(tx: Db, deviceId: string): Promise<void> {
  const [device] = await tx
    .select({ sealed: cloudDevices.diskKeyCiphertext })
    .from(cloudDevices)
    .where(eq(cloudDevices.id, deviceId))
    .for(`update`)
  const [oldest] = await tx
    .select()
    .from(cloudRetiredDiskKeys)
    .where(and(eq(cloudRetiredDiskKeys.deviceId, deviceId), isNull(cloudRetiredDiskKeys.settledAt)))
    .orderBy(asc(cloudRetiredDiskKeys.createdAt))
    .limit(1)
  if (!device || !oldest) return
  if (device.sealed) await tx.insert(cloudRetiredDiskKeys).values({ deviceId, hostId: oldest.hostId, ciphertext: device.sealed })
  await tx.update(cloudDevices).set({ diskKeyCiphertext: oldest.ciphertext }).where(eq(cloudDevices.id, deviceId))
  await tx.delete(cloudRetiredDiskKeys).where(eq(cloudRetiredDiskKeys.id, oldest.id))
  await settleRetiredKeys(tx, deviceId)
}

/** The disk in use has the current key: a reset that retired older ones ran,
 *  so none of them is the backups' any more. They stay stored. */
export const settleRetiredKeys = (tx: Db, deviceId: string) =>
  tx
    .update(cloudRetiredDiskKeys)
    .set({ settledAt: sql`now()` })
    .where(and(eq(cloudRetiredDiskKeys.deviceId, deviceId), isNull(cloudRetiredDiskKeys.settledAt)))

/** `hostId` confirmed a reset: the disk it had and the backups are gone, and
 *  with them the use of the keys it retired. Unless another host, where the
 *  device was before, may still have a copy. */
export async function dropRetiredKeys(database: Db, deviceId: string, hostId: string): Promise<void> {
  await settleRetiredKeys(database, deviceId)
  await database.delete(cloudRetiredDiskKeys).where(
    and(
      eq(cloudRetiredDiskKeys.deviceId, deviceId),
      sql`NOT EXISTS (
        SELECT 1 FROM cloud_device_events e
        JOIN cloud_hosts h ON h.id::text IN (e.detail->>'hostId', e.detail->>'hostLost')
        WHERE e.cloud_device_id = ${deviceId} AND h.id <> ${hostId}
      )`
    )
  )
}

// ── The operator hears of it ───────────────────────────────────────────────

const reported = new Set<string>()
function report(key: string, message: string, deviceId?: string) {
  if (reported.has(key)) return
  reported.add(key)
  console.error(`[cloud] ${deviceId ? `device ${deviceId}: ` : ``}${message}`)
  captureMessage(`cloud disk key: ${message}`, {
    level: `error`,
    fingerprint: [`cloud-disk-key`, key],
    ...(deviceId ? { extra: { deviceId } } : {}),
  })
}

/** Once per process and device, until its key opens again. */
export function reportDiskKey(deviceId: string, why: `unreadable` | `missing`): void {
  report(
    deviceId,
    why === `unreadable`
      ? `the stored key does not open (VAULT_KEY / VAULT_KEYS_RETIRED): the device waits, nothing is changed`
      : `no key is stored for its disk or backup: the device waits, nothing is changed`,
    deviceId
  )
}

/** A pass found the keys of all these devices usable. */
export function diskKeysOk(deviceIds: readonly string[]): void {
  for (const id of deviceIds) reported.delete(id)
  if (deviceIds.length > 0) reported.delete(`vault`)
}

// ── At start ───────────────────────────────────────────────────────────────

/** A server that commands hosts seals disk keys: under a key of its own, not
 *  one derived from the auth secret, which is replaced for other reasons. */
export function assertDiskKeyVault(env: NodeJS.ProcessEnv = process.env): void {
  if (!env.CLOUD_HOST_SIGNING_KEY?.trim()) return
  if (assertVaultConfigured().derived) {
    throw new VaultConfigError(`CLOUD_HOST_SIGNING_KEY is set without VAULT_KEY: a server with cloud hosts needs a vault key of its own`)
  }
}

/** Whether the stored disk keys open; the operator hears of those that don't. */
export async function checkDiskKeys(database: Db = db): Promise<{ stored: number; unreadable: number }> {
  const result = await storedKeys(database)
  if (result.unreadable > 0) {
    report(`boot`, `${result.unreadable} of ${result.stored} stored keys do not open (VAULT_KEY / VAULT_KEYS_RETIRED): their devices wait, nothing is changed`)
  }
  return result
}

/** server-bun.ts: a missing vault key stops the start (the running version
 *  stays); keys that don't open only raise the alert. */
export function startDiskKeyCheck(): void {
  assertDiskKeyVault()
  if (!process.env.CLOUD_HOST_SIGNING_KEY?.trim()) return
  void checkDiskKeys().catch((err: unknown) => console.error(`[cloud] stored disk keys not checked`, err))
}
