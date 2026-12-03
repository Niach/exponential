// #EXP-2363: a member's cloud device actions (fixtures/cloud-device.json,
// #EXP-2362: its `$comment` is the spec). ONE entrypoint, `runCloudAction`,
// behind tRPC `cloud.*` and MCP `exponential_devices {op: "cloud_*"}`: it
// gathers the inputs of the spec's `cloudAction` (state, caller, plan, hours,
// capacity), lets the TS reference decide, and either throws THE refusal
// (its tRPC code + copy) or writes the next state plus an `action` event row.
// The scheduler (#EXP-2366) converges the VMs to that state and marks the
// event handled; nothing here talks to a host.
import { TRPCError } from "@trpc/server"
import { and, desc, eq, gt, inArray, isNull, lte, ne, or, sql } from "drizzle-orm"
import {
  CLOUD_DEVICE,
  CLOUD_TIERS,
  cloudAction,
  hoursUsedUp,
  periodEnd,
  type CloudAction,
  type CloudActionResult,
  type CloudState,
  type CloudTier,
} from "@exp/domain-contract/cloud-device"
import { cloudDeviceEvents, cloudDevices, cloudEntitlements, cloudHosts, cloudImages, devices } from "@/db/schema"
import type { db as Database } from "@/db/connection"
import { isUniqueViolation } from "@/lib/trpc/db-errors"
import { mintCloudInstallToken } from "@/lib/auth/cli-install-token"

type Tx = Parameters<Parameters<typeof Database.transaction>[0]>[0]

export type CloudDeviceRow = typeof cloudDevices.$inferSelect

/** The usage period of a member's hours: its end and the seconds used. */
export type CloudUsage = { periodStart: string; periodEnd: string; activeSeconds: number }

/** What an action reads and writes; the real one is SQL (`sqlCloudStore`),
 *  the fixture replay a fake. */
export interface CloudStore {
  now(): Date
  /** A device by id (any state, deleted too). */
  device(id: string, lock: boolean): Promise<CloudDeviceRow | null>
  /** The member's device that is not deleted. */
  liveDeviceOf(userId: string, lock: boolean): Promise<CloudDeviceRow | null>
  /** Whether a non-owner may see the device (it is shared with one of their teams). */
  sharedWith(device: CloudDeviceRow, userId: string): Promise<boolean>
  /** The member's best active entitlement tier (null = no plan). */
  entitlementTier(userId: string): Promise<CloudTier | null>
  /** The member's current hours period (null = never had a device). */
  usage(userId: string): Promise<CloudUsage | null>
  /** A host has room for a VM of this tier. */
  hasCapacity(tier: CloudTier): Promise<boolean>
  defaultImage(): Promise<string | null>
  insert(row: typeof cloudDevices.$inferInsert): Promise<CloudDeviceRow>
  update(id: string, patch: Partial<typeof cloudDevices.$inferInsert>): Promise<CloudDeviceRow>
  event(row: typeof cloudDeviceEvents.$inferInsert): Promise<void>
  /** A fresh guest install token for the device (cli-install-token.ts). */
  mintInstallToken(userId: string, cloudDeviceId: string): Promise<string>
}

export type CloudActionInput =
  | { action: `create`; callerId: string }
  | { action: Exclude<CloudAction, `create`>; callerId: string; id: string }

/** `installToken` (create, reset) = the guest's one-time `expi_` token for
 *  the host's Create/Reset command: SERVER-ONLY, never on a wire to a client
 *  (the scheduler, #EXP-2366, remints one past its TTL at dispatch). */
export type CloudActionDone = { device: CloudDeviceRow; queued: boolean; installToken?: string }

const TIER_ORDER: CloudTier[] = [`s`, `m`]

/** The refusal as the tRPC error every client shows (code + copy). */
export function refusalError(result: Extract<CloudActionResult, { ok: false }>): TRPCError {
  return new TRPCError({ code: result.code as TRPCError[`code`], message: result.message })
}

/** The usage period a member's hours count in at `now` (a passed period
 *  rolls over to a fresh one: nothing used). */
export function currentUsage(usage: CloudUsage | null, now: Date): CloudUsage {
  const iso = now.toISOString().replace(/\.\d{3}Z$/, `Z`)
  if (!usage || Date.parse(usage.periodEnd) <= now.getTime()) {
    return { periodStart: iso, periodEnd: periodEnd(iso), activeSeconds: 0 }
  }
  return usage
}

export async function runCloudAction(store: CloudStore, input: CloudActionInput): Promise<CloudActionDone> {
  const now = store.now()
  if (input.action === `create`) {
    const ownerId = input.callerId
    const live = await store.liveDeviceOf(ownerId, true)
    const tier = await store.entitlementTier(ownerId)
    const usage = currentUsage(await store.usage(ownerId), now)
    const hoursTier = tier ?? (live?.tier as CloudTier | undefined) ?? `s`
    const capacity = await store.hasCapacity(tier ?? `s`)
    const result = cloudAction({
      action: `create`,
      caller: `owner`,
      state: (live?.state as CloudState | undefined) ?? null,
      entitled: tier !== null,
      hoursLeft: !hoursUsedUp(hoursTier, usage.activeSeconds),
      capacity,
      periodEnd: usage.periodEnd,
    })
    if (!result.ok) throw refusalError(result)
    let device: CloudDeviceRow
    try {
      device = await store.insert({
        userId: ownerId,
        tier: tier!,
        state: result.state,
        queued: result.queued,
        step: CLOUD_DEVICE.createSteps[0].key,
        imageVersion: await store.defaultImage(),
        // The member's hours carry over within the period: a delete and a
        // new create never restart the count.
        periodStart: new Date(usage.periodStart),
        activeSeconds: usage.activeSeconds,
      })
    } catch (e) {
      // Two creates racing: the partial unique index is the one-per-person rule.
      if (isUniqueViolation(e)) {
        throw refusalError({ ok: false, refusal: `alreadyExists`, ...refusalCopy(`alreadyExists`) })
      }
      throw e
    }
    await store.event({
      cloudDeviceId: device.id,
      kind: `action`,
      name: `create`,
      fromState: null,
      toState: result.state,
      actorUserId: ownerId,
      detail: { tier: device.tier, queued: result.queued },
    })
    return { device, queued: result.queued, installToken: await store.mintInstallToken(ownerId, device.id) }
  }

  const device = await store.device(input.id, true)
  // A device the caller can neither own nor see does not exist for them.
  const visible =
    device !== null && (device.userId === input.callerId || (await store.sharedWith(device, input.callerId)))
  const state = visible ? (device!.state as CloudState) : null
  const ownerId = device?.userId ?? input.callerId
  const tier = visible ? await store.entitlementTier(ownerId) : null
  const usage = currentUsage(visible ? await store.usage(ownerId) : null, now)
  const deviceTier = (device?.tier as CloudTier | undefined) ?? `s`
  const result = cloudAction({
    action: input.action,
    caller: device?.userId === input.callerId ? `owner` : `other`,
    state,
    entitled: tier !== null,
    hoursLeft: !hoursUsedUp(deviceTier, usage.activeSeconds),
    capacity: visible && state !== `deleted` ? await store.hasCapacity(deviceTier) : true,
    periodEnd: usage.periodEnd,
  })
  if (!result.ok) throw refusalError(result)
  const patch: Partial<typeof cloudDevices.$inferInsert> = { state: result.state, queued: false }
  if (input.action === `reset`) {
    // A new disk from the clean image: the progress starts over.
    Object.assign(patch, { step: CLOUD_DEVICE.createSteps[0].key, diskBytes: 0, imageVersion: await store.defaultImage() })
  }
  if (input.action === `delete`) patch.deletedAt = now
  const next = await store.update(device!.id, patch)
  await store.event({
    cloudDeviceId: device!.id,
    kind: `action`,
    name: input.action,
    fromState: state,
    toState: result.state,
    actorUserId: input.callerId,
    // Delete removes the disk AND its backups (the scheduler's part).
    detail: input.action === `delete` ? { removeBackups: true } : null,
  })
  // A reset is a new disk: the guest signs in again with a new token.
  const installToken = input.action === `reset` ? await store.mintInstallToken(next.userId, next.id) : undefined
  return { device: next, queued: false, ...(installToken ? { installToken } : {}) }
}

function refusalCopy(refusal: keyof typeof CLOUD_DEVICE.refusals): { code: string; message: string } {
  const { code, copy } = CLOUD_DEVICE.refusals[refusal]
  return { code, message: copy }
}

// ── The SQL store ──────────────────────────────────────────────────────────

const LIVE_ON_HOST: CloudState[] = [`creating`, `running`, `resetting`]

/** The member's best active entitlement tier at `now` (null = none). */
export async function activeEntitlementTier(db: Tx | typeof Database, userId: string, now: Date): Promise<CloudTier | null> {
  const rows = await db
    .select({ tier: cloudEntitlements.tier })
    .from(cloudEntitlements)
    .where(
      and(
        eq(cloudEntitlements.userId, userId),
        isNull(cloudEntitlements.revokedAt),
        lte(cloudEntitlements.startsAt, now),
        or(isNull(cloudEntitlements.endsAt), gt(cloudEntitlements.endsAt, now))
      )
    )
  let best: CloudTier | null = null
  for (const { tier } of rows) {
    const t = tier as CloudTier
    if (!TIER_ORDER.includes(t)) continue
    if (best === null || TIER_ORDER.indexOf(t) > TIER_ORDER.indexOf(best)) best = t
  }
  return best
}

/** Whether an active, fresh host has room for one more VM of `tier`: under
 *  its VM cap, the RAM of its booted VMs plus this one within its RAM, every
 *  placed disk plus this one within its disk. No hosts = no room (Queued). */
export async function hostHasRoom(db: Tx | typeof Database, tier: CloudTier, now: Date): Promise<boolean> {
  const fresh = new Date(now.getTime() - CLOUD_DEVICE.hostLostMinutes * 60_000)
  const hosts = await db
    .select({ id: cloudHosts.id, capacity: cloudHosts.capacity, maxVms: cloudHosts.maxVms })
    .from(cloudHosts)
    .where(and(eq(cloudHosts.status, `active`), gt(cloudHosts.lastSeenAt, fresh)))
  if (hosts.length === 0) return false
  const placed = await db
    .select({ hostId: cloudDevices.hostId, tier: cloudDevices.tier, state: cloudDevices.state })
    .from(cloudDevices)
    .where(
      and(
        inArray(
          cloudDevices.hostId,
          hosts.map((h) => h.id)
        ),
        ne(cloudDevices.state, `deleted`)
      )
    )
  const want = CLOUD_TIERS[tier]
  return hosts.some((host) => {
    if (!host.capacity) return false
    const mine = placed.filter((p) => p.hostId === host.id)
    if (mine.length >= host.maxVms) return false
    let ramMb = want.ramGb * 1024
    let diskGb = want.diskGb
    for (const p of mine) {
      const t = CLOUD_TIERS[p.tier as CloudTier] ?? CLOUD_TIERS.s
      diskGb += t.diskGb
      if (LIVE_ON_HOST.includes(p.state as CloudState)) ramMb += t.ramGb * 1024
    }
    return ramMb <= host.capacity.ramMb && diskGb <= host.capacity.diskGb
  })
}

/** The SQL store over one transaction (`FOR UPDATE` on the device row). */
export function sqlCloudStore(tx: Tx, now: Date = new Date()): CloudStore {
  return {
    now: () => now,
    async device(id, lock) {
      const q = tx.select().from(cloudDevices).where(eq(cloudDevices.id, id)).limit(1)
      const [row] = lock ? await q.for(`update`) : await q
      return row ?? null
    },
    async liveDeviceOf(userId, lock) {
      const q = tx
        .select()
        .from(cloudDevices)
        .where(and(eq(cloudDevices.userId, userId), ne(cloudDevices.state, `deleted`)))
        .limit(1)
      const [row] = lock ? await q.for(`update`) : await q
      return row ?? null
    },
    async sharedWith(device, userId) {
      if (!device.deviceRowId) return false
      const result = await tx.execute(sql`
        SELECT 1 FROM ${devices} d
        WHERE d.id = ${device.deviceRowId}
          AND d.shared_team_ids && ARRAY(SELECT team_id FROM team_members WHERE user_id = ${userId})
        LIMIT 1`)
      return result.rows.length > 0
    },
    entitlementTier: (userId) => activeEntitlementTier(tx, userId, now),
    async usage(userId) {
      // The member's latest device (a deleted one too): hours are per person.
      const [row] = await tx
        .select({ periodStart: cloudDevices.periodStart, activeSeconds: cloudDevices.activeSeconds })
        .from(cloudDevices)
        .where(eq(cloudDevices.userId, userId))
        .orderBy(desc(cloudDevices.createdAt))
        .limit(1)
      if (!row) return null
      const start = row.periodStart.toISOString().replace(/\.\d{3}Z$/, `Z`)
      return { periodStart: start, periodEnd: periodEnd(start), activeSeconds: row.activeSeconds }
    },
    hasCapacity: (tier) => hostHasRoom(tx, tier, now),
    async defaultImage() {
      const [row] = await tx
        .select({ version: cloudImages.version })
        .from(cloudImages)
        .where(and(eq(cloudImages.isDefault, true), isNull(cloudImages.retiredAt)))
        .limit(1)
      return row?.version ?? null
    },
    async insert(row) {
      const [inserted] = await tx.insert(cloudDevices).values(row).returning()
      return inserted
    },
    async update(id, patch) {
      const [updated] = await tx.update(cloudDevices).set(patch).where(eq(cloudDevices.id, id)).returning()
      return updated
    },
    async event(row) {
      await tx.insert(cloudDeviceEvents).values(row)
    },
    async mintInstallToken(userId, cloudDeviceId) {
      return (await mintCloudInstallToken(tx, userId, cloudDeviceId, now)).token
    },
  }
}

// ── The guest's register (devices.register) ────────────────────────────────

export const CLOUD_KIND_REFUSAL = `Only a cloud device registers as cloud`

/** A register's kind is the SERVER's call: a session redeemed from a cloud
 *  device's install token (`cloudDeviceId`) registers `cloud` whatever it
 *  claims; any other session claiming `cloud` is refused (null). */
export function registerKind<K extends string>(claimed: K | `cloud`, cloudDeviceId: string | null): K | `cloud` | null {
  if (cloudDeviceId) return `cloud`
  return claimed === `cloud` ? null : claimed
}

/** The live cloud device whose guest token this session was redeemed from. */
export async function cloudDeviceOfSession(
  db: Tx | typeof Database,
  userId: string,
  sessionId: string | null | undefined
): Promise<string | null> {
  if (!sessionId) return null
  const [row] = await db
    .select({ id: cloudDevices.id })
    .from(cloudDevices)
    .where(
      and(eq(cloudDevices.userId, userId), eq(cloudDevices.authSessionId, sessionId), ne(cloudDevices.state, `deleted`))
    )
    .limit(1)
  return row?.id ?? null
}

/** Point the cloud device at the devices row its guest registered (the
 *  shape's share mirror follows by trigger). */
export async function linkCloudDevice(db: Tx | typeof Database, cloudDeviceId: string, deviceRowId: string): Promise<void> {
  await db
    .update(cloudDevices)
    .set({ deviceRowId })
    .where(and(eq(cloudDevices.id, cloudDeviceId), sql`${cloudDevices.deviceRowId} IS DISTINCT FROM ${deviceRowId}`))
}
