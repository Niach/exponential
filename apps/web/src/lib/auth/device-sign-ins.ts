// #EXP-2934: removing a computer cuts it off. `device_sign_ins` keeps which
// sign-ins (an `auth_sessions` row, or the API key of a token daemon) each
// machine registered with, `apikeys.minted_by_sign_in_id` which sign-in made
// a key. Remove ends the machine's sign-ins with the keys they made, and the
// machine comes back only with a sign-in newer than the removal.
//
// - SHARED: the desktop app and the background service of one computer use
//   one data dir and so one sign-in and one stored key (desktop
//   `runner/src/computer.rs` `served_dir`), and older builds listed them as
//   two devices. Remove ends the sign-in all the same: the other entry signs
//   in again. Only the sign-in that ASKS stays, when another device in use
//   (last seen no earlier than the removed one, give or take
//   `STILL_USED_MS`) has it too: clearing an old entry in the app never signs
//   that app out (#EXP-2919). A merge notes the app's sign-in on both devices.
// - INSTALLS go with the sign-in they registered on (`installs.sign_in_id`),
//   a viewer app's too, which stands under no device row.
// - UNKNOWN: a computer that was away since before the links is signed out,
//   its installs too, when it next registers or beats.
// - A CLOUD DEVICE is deleted, never removed: its machine would run on unseen.
import { TRPCError } from "@trpc/server"
import { and, desc, eq, gt, gte, inArray, isNull, like, ne, or, sql, type SQL } from "drizzle-orm"
import type { AnyPgColumn } from "drizzle-orm/pg-core"
import { apikeys, authSessions } from "@/db/auth-schema"
import { cloudDevices, deviceRemovals, devices, deviceSignIns, fcmTokens, installs, sessions } from "@/db/schema"
import { lockRemovals } from "@/lib/auth/access-ends"
import { wayOfSignIn } from "@/lib/auth/signed-in-with"
import { parseApiKeyMetadata } from "@/lib/auth/api-key-kind"
import { dropReaderKeysInTx } from "@/lib/sessions/tree-keys"
import type { Tx } from "@/lib/sessions/tx"
import type { Context } from "@/lib/trpc"

type Db = Context[`db`]
type Machine = { userId: string; deviceId: string }

// What this process already wrote, so a heartbeat costs no query.
const NOTED_MAX = 20_000
const noted = new Set<string>()
const notedKey = (machine: Machine, signInId: string) => `${machine.userId}\0${machine.deviceId}\0${signInId}`

function remember(key: string): void {
  if (noted.size >= NOTED_MAX) noted.clear()
  noted.add(key)
}

async function noteInTx(tx: Db | Tx, machine: Machine, signInId: string): Promise<void> {
  await tx.insert(deviceSignIns).values({ ...machine, signInId }).onConflictDoNothing()
}

/** A heartbeat the machine's row accepted: its sign-in is this one. */
export async function noteDeviceSignIn(db: Db, machine: Machine, signInId: string | null | undefined): Promise<void> {
  if (!signInId) return
  const key = notedKey(machine, signInId)
  if (noted.has(key)) return
  await noteInTx(db, machine, signInId)
  remember(key)
}

const STILL_USED_MS = 10 * 60_000

/** Those of `signInIds` that another device in the account's list uses.
 *  `lastSeenAt` = the removed machine's: a computer that is off keeps its
 *  own two devices' times together, so now is not the measure. */
async function usedElsewhere(
  tx: Db | Tx,
  machine: Machine,
  signInIds: readonly string[],
  lastSeenAt: Date | null
): Promise<Set<string>> {
  if (signInIds.length === 0) return new Set()
  const rows = await tx
    .select({ id: deviceSignIns.signInId })
    .from(deviceSignIns)
    .innerJoin(devices, and(eq(devices.userId, deviceSignIns.userId), eq(devices.deviceId, deviceSignIns.deviceId)))
    .where(
      and(
        eq(deviceSignIns.userId, machine.userId),
        ne(deviceSignIns.deviceId, machine.deviceId),
        lastSeenAt ? gte(devices.lastSeenAt, new Date(lastSeenAt.getTime() - STILL_USED_MS)) : undefined,
        inArray(deviceSignIns.signInId, [...signInIds])
      )
    )
  return new Set(rows.map((row) => row.id))
}

/** `inArray` as ONE parameter: a computer may have made more keys than a query
 *  takes parameters. */
const oneOf = (column: AnyPgColumn, ids: readonly string[]) => sql`${column} = ANY(${sql.param([...ids])}::text[])`

/** `ids` with every key made under them, at any depth. Each round locks what
 *  it found: a mint and an install's registration hold their sign-in's row
 *  (`holdSignInInTx`), so what they made meanwhile is in the next round or is
 *  never handed out. */
async function withKeysUnderInTx(tx: Tx, userId: string, ids: readonly string[]): Promise<string[]> {
  await tx
    .select({ id: authSessions.id })
    .from(authSessions)
    .where(and(eq(authSessions.userId, userId), oneOf(authSessions.id, ids)))
    .for(`update`)
  const all = new Set(ids)
  let from = [...ids]
  let first = true
  while (from.length > 0) {
    const under = or(oneOf(apikeys.mintedBySignInId, from), oneOf(apikeys.mintedByKeyId, from))
    const rows = await tx
      .select({ id: apikeys.id })
      .from(apikeys)
      .where(and(eq(apikeys.referenceId, userId), first ? or(oneOf(apikeys.id, from), under) : under))
      .orderBy(apikeys.id)
      .for(`update`)
    // The first round's own keys go round again: what they were making.
    from = rows.map((row) => row.id).filter((id) => first || !all.has(id))
    for (const id of from) all.add(id)
    first = false
  }
  return [...all]
}

/** Ends sign-ins with the keys made under them and what registered on any of
 *  these. */
export async function endSignInsInTx(tx: Tx, userId: string, signInIds: readonly string[]): Promise<void> {
  if (signInIds.length === 0) return
  const ids = await withKeysUnderInTx(tx, userId, signInIds)
  await tx.delete(authSessions).where(and(eq(authSessions.userId, userId), oneOf(authSessions.id, ids)))
  await tx.delete(apikeys).where(and(eq(apikeys.referenceId, userId), oneOf(apikeys.id, ids)))
  await noteComputersSignedOutInTx(tx, userId, ids)
  await revokeInstallsInTx(tx, and(eq(installs.userId, userId), oneOf(installs.signInId, ids)))
  await tx.delete(fcmTokens).where(and(eq(fcmTokens.userId, userId), oneOf(fcmTokens.signInId, ids)))
}

/** The devices left without a sign-in now that `ids` ended say so in every
 *  list (`devices.signed_out`). After the deletes: a beat holds its sign-in's
 *  row, then the device's (`noteSignedInAgain`). The caller holds
 *  `lockRemovals`: two that end at once would each count the other's. */
export async function noteComputersSignedOutInTx(tx: Tx, userId: string, ids: readonly string[]): Promise<void> {
  if (ids.length === 0) return
  const links = await tx
    .select({ deviceId: deviceSignIns.deviceId, signInId: deviceSignIns.signInId })
    .from(deviceSignIns)
    .where(eq(deviceSignIns.userId, userId))
  const ending = new Set(ids)
  const hit = [...new Set(links.filter((link) => ending.has(link.signInId)).map((link) => link.deviceId))]
  if (hit.length === 0) return
  const others = links.filter((link) => hit.includes(link.deviceId) && !ending.has(link.signInId))
  const otherIds = [...new Set(others.map((link) => link.signInId))]
  const now = new Date()
  const standing = new Set(
    otherIds.length === 0
      ? []
      : [
          ...(await tx.select({ id: authSessions.id }).from(authSessions).where(and(inArray(authSessions.id, otherIds), gt(authSessions.expiresAt, now)))),
          ...(await tx.select({ id: apikeys.id }).from(apikeys).where(and(inArray(apikeys.id, otherIds), or(isNull(apikeys.expiresAt), gt(apikeys.expiresAt, now))))),
        ].map((row) => row.id)
  )
  const stays = new Set(others.filter((link) => standing.has(link.signInId)).map((link) => link.deviceId))
  const out = hit.filter((deviceId) => !stays.has(deviceId))
  if (out.length === 0) return
  await tx
    .update(devices)
    .set({ signedOut: true })
    .where(and(eq(devices.userId, userId), isNull(devices.spaceHostId), inArray(devices.deviceId, out)))
}

/** A device marked as signed out registered or beat: it is back only if the
 *  sign-in it used still stands. One that ends meanwhile waits for this, and
 *  marks it again. */
export async function noteSignedInAgain(db: Db, machine: Machine, signInId: string | null | undefined): Promise<void> {
  if (!signInId) return
  await db.transaction(async (tx) => {
    // Before both rows: `devices.remove` takes them the other way round.
    await lockRemovals(tx, machine.userId)
    if (!(await holdSignInInTx(tx, machine.userId, signInId))) return
    // Its end finds the device by this.
    await noteInTx(tx, machine, signInId)
    await tx.update(devices).set({ signedOut: false }).where(and(eq(devices.userId, machine.userId), eq(devices.deviceId, machine.deviceId)))
  })
}

/** Peers reach a computer, and wrap tree keys for it, through its installs.
 *  A revoked one starts over with a new identity at the next sign-in. */
export async function revokeInstallsInTx(tx: Tx, which: SQL | undefined): Promise<void> {
  const live = await tx.select({ id: installs.id }).from(installs).where(and(which, isNull(installs.revokedAt)))
  const ids = live.map((row) => row.id)
  if (ids.length === 0) return
  await tx.update(installs).set({ revokedAt: new Date() }).where(inArray(installs.id, ids))
  await dropReaderKeysInTx(tx, { installIds: ids })
}

const signInsOf = (machine: Machine) => and(eq(deviceSignIns.userId, machine.userId), eq(deviceSignIns.deviceId, machine.deviceId))

/** What a Remove does with the machine's sign-ins: `ending`, and `kept` = the
 *  one that asks, while another device in use has it too. */
async function endingWith(
  tx: Db | Tx,
  machine: Machine & { lastSeenAt: Date | null },
  askingSignInId: string | null
): Promise<{ ending: string[]; kept: Set<string> }> {
  const linked = (await tx.select({ id: deviceSignIns.signInId }).from(deviceSignIns).where(signInsOf(machine))).map((row) => row.id)
  const kept = await usedElsewhere(tx, machine, linked.filter((id) => id === askingSignInId), machine.lastSeenAt)
  return { ending: linked.filter((id) => !kept.has(id)), kept }
}

/** The keys of the sessions that run on the machine. */
async function endSessionKeysOnInTx(tx: Tx, machine: Machine): Promise<void> {
  const rows = await tx
    .select({ id: apikeys.id, metadata: apikeys.metadata })
    .from(apikeys)
    .where(and(eq(apikeys.referenceId, machine.userId), like(apikeys.metadata, `%"sessionId"%`)))
  const bound = rows.flatMap((row) => {
    const sessionId = parseApiKeyMetadata(row.metadata).sessionId
    return sessionId ? [{ id: row.id, sessionId }] : []
  })
  if (bound.length === 0) return
  const here = await tx
    .select({ id: sessions.id })
    .from(sessions)
    .where(and(inArray(sessions.id, [...new Set(bound.map((row) => row.sessionId))]), eq(sessions.deviceId, machine.deviceId)))
  const ids = new Set(here.map((row) => row.id))
  const doomed = bound.filter((row) => ids.has(row.sessionId)).map((row) => row.id)
  if (doomed.length > 0) await tx.delete(apikeys).where(oneOf(apikeys.id, doomed))
}

// `devices.remove` takes this first: two devices on one sign-in removed at
// the same moment would each see the other and keep it.
export { lockRemovals }

export const REMOVE_CLOUD_DEVICE_MESSAGE = `A cloud device is deleted, not removed`

/**
 * `devices.remove`, in its transaction (`lockRemovals` and
 * `lockDeviceShares` held) and BEFORE the row goes: ends the machine's
 * sign-ins and revokes its keys and installs. `askingSignInId` = the caller's.
 */
export async function cutOffDeviceInTx(
  tx: Tx,
  machine: Machine & { rowId: string; lastSeenAt: Date | null },
  askingSignInId: string | null
): Promise<void> {
  const [cloud] = await tx
    .select({ id: cloudDevices.id })
    .from(cloudDevices)
    .where(and(eq(cloudDevices.deviceRowId, machine.rowId), ne(cloudDevices.state, `deleted`)))
    .limit(1)
  if (cloud) throw new TRPCError({ code: `BAD_REQUEST`, message: REMOVE_CLOUD_DEVICE_MESSAGE })

  const { ending, kept } = await endingWith(tx, machine, askingSignInId)
  await endSignInsInTx(tx, machine.userId, ending)
  await endSessionKeysOnInTx(tx, machine)
  // On a shared sign-in the install may be the remaining device's app.
  if (kept.size === 0) {
    await revokeInstallsInTx(tx, and(eq(installs.userId, machine.userId), eq(installs.deviceId, machine.rowId)))
  }
  await tx.delete(deviceSignIns).where(signInsOf(machine))
}

/** The labels of the other listed devices that a Remove of this one signs
 *  out: they have used a live sign-in it ends, or a live key made under one.
 *  A device that signed in anew since is still named. */
export async function alsoSignedOut(
  db: Db,
  machine: Machine & { lastSeenAt: Date | null },
  askingSignInId: string | null
): Promise<string[]> {
  const { ending } = await endingWith(db, machine, askingSignInId)
  if (ending.length === 0) return []
  const { rows } = await db.execute<{ label: string }>(sql`
    WITH RECURSIVE ended AS (
      SELECT id, true AS live FROM auth_sessions WHERE user_id = ${machine.userId} AND ${oneOf(authSessions.id, ending)} AND expires_at > (now() AT TIME ZONE 'utc')
      UNION
      SELECT id, enabled IS NOT FALSE AND (expires_at IS NULL OR expires_at > (now() AT TIME ZONE 'utc')) FROM apikeys WHERE reference_id = ${machine.userId}
        AND (${oneOf(apikeys.id, ending)} OR ${oneOf(apikeys.mintedBySignInId, ending)} OR ${oneOf(apikeys.mintedByKeyId, ending)})
      UNION
      SELECT made.id, made.enabled IS NOT FALSE AND (made.expires_at IS NULL OR made.expires_at > (now() AT TIME ZONE 'utc')) FROM apikeys made JOIN ended ON made.minted_by_key_id = ended.id OR made.minted_by_sign_in_id = ended.id
        WHERE made.reference_id = ${machine.userId}
    )
    SELECT coalesce(nullif(btrim(d.label), ''), d.device_id) AS label FROM devices d
    WHERE d.user_id = ${machine.userId} AND d.device_id <> ${machine.deviceId} AND d.space_host_id IS NULL
      AND EXISTS (SELECT 1 FROM device_sign_ins s JOIN ended ON ended.id = s.sign_in_id AND ended.live WHERE s.user_id = d.user_id AND s.device_id = d.device_id)
    ORDER BY d.last_seen_at DESC NULLS LAST, d.id`)
  return rows.map((row) => row.label)
}

/** The Remove confirm's {devices} (prompts.json `remove-device`): one that
 *  has the removed device's own name is "the other" one. */
export function signedOutText(name: string, labels: readonly string[]): string | null {
  const names = [...new Set(labels.map((label) => (label === name ? `the other ${label}` : label)))]
  if (names.length === 0) return null
  if (names.length === 1) return names[0]!
  return `${names.slice(0, -1).join(`, `)} and ${names.at(-1)}`
}

/** `devices.merge` went through: the caller, the desktop app, belongs to both
 *  devices of its computer. */
export async function noteMergedSignInInTx(tx: Tx, userId: string, deviceIds: readonly string[], signInId: string | null | undefined): Promise<void> {
  if (!signInId) return
  for (const deviceId of deviceIds) await noteInTx(tx, { userId, deviceId }, signInId)
}

/** When the sign-in was made; null = it no longer stands. */
async function signedInAt(tx: Tx, userId: string, signInId: string): Promise<Date | null> {
  const [session] = await tx
    .select({ at: authSessions.createdAt })
    .from(authSessions)
    .where(and(eq(authSessions.id, signInId), eq(authSessions.userId, userId)))
    .limit(1)
  if (session) return session.at
  const [key] = await tx
    .select({ at: apikeys.createdAt })
    .from(apikeys)
    .where(and(eq(apikeys.id, signInId), eq(apikeys.referenceId, userId)))
    .limit(1)
  return key?.at ?? null
}

export type Admission = {
  admitted: boolean
  /** The refused sign-in ended here: drop the caches. */
  ended: boolean
}

/**
 * A machine registers (`launch` = the first register of a fresh start), or
 * its heartbeat found no row (`launch` null: asks, never brings it back).
 * While its removal stands it is refused, and a sign-in older than the
 * removal ends now: the computer was away, or its sign-in wasn't known, when
 * it was removed. The caller holds `lockRemovals`, then `lockDeviceShares`, so a Remove running
 * meanwhile sees the sign-in noted here.
 */
export async function admitDeviceInTx(
  tx: Tx,
  machine: Machine,
  signInId: string | null | undefined,
  launch: boolean | null
): Promise<Admission> {
  const removal = and(eq(deviceRemovals.userId, machine.userId), eq(deviceRemovals.deviceId, machine.deviceId))
  const [removed] = await tx
    .select({
      removedAt: deviceRemovals.removedAt,
      signInRequired: deviceRemovals.signInRequired,
      lastSeenAt: deviceRemovals.lastSeenAt,
    })
    .from(deviceRemovals)
    .where(removal)
    .limit(1)
  if (removed) {
    let back = launch === true
    if (removed.signInRequired) {
      const at = signInId ? await signedInAt(tx, machine.userId, signInId) : null
      const fresh = at !== null && at > removed.removedAt
      if (!fresh && signInId && !(await usedElsewhere(tx, machine, [signInId], removed.lastSeenAt)).has(signInId)) {
        await endSignInsInTx(tx, machine.userId, [signInId])
        return { admitted: false, ended: true }
      }
      // The new sign-in is the go-ahead: a desktop app that signed in again
      // without a restart registers without `launch`.
      back = fresh && launch !== null
    }
    if (!back) return { admitted: false, ended: false }
    await tx.delete(deviceRemovals).where(removal)
  }
  if (signInId && launch !== null) await noteInTx(tx, machine, signInId)
  return { admitted: true, ended: false }
}

/** Holds the caller's sign-in (a session, or a computer's API key) until the
 *  transaction ends, so a Remove meanwhile waits and then ends what was made
 *  here too. False = it has ended. */
export async function holdSignInInTx(tx: Tx, userId: string, signInId: string): Promise<boolean> {
  const [session] = await tx
    .select({ id: authSessions.id })
    .from(authSessions)
    .where(and(eq(authSessions.id, signInId), eq(authSessions.userId, userId)))
    .limit(1)
    .for(`key share`)
  if (session) return true
  const [key] = await tx
    .select({ id: apikeys.id })
    .from(apikeys)
    .where(and(eq(apikeys.id, signInId), eq(apikeys.referenceId, userId)))
    .limit(1)
    .for(`key share`)
  return key !== undefined
}

/** Marks a key just made with the sign-in that made it. False = that
 *  sign-in ended meanwhile: the caller deletes the key. */
export async function tieKeyToSignIn(db: Db, userId: string, keyId: string, signInId: string): Promise<boolean> {
  return db.transaction(async (tx) => {
    if (!(await holdSignInInTx(tx, userId, signInId))) return false
    await tx.update(apikeys).set({ mintedBySignInId: signInId, signedInWith: await wayOfSignIn(tx, signInId) }).where(eq(apikeys.id, keyId))
    return true
  })
}

// Keys looked at lately (`learnKeySignIn`): once per process and 10 minutes.
const LEARN_EVERY_MS = 10 * 60_000
const learned = new Map<string, number>()

/** A computer's key from before #EXP-2934 carries no sign-in: its first use
 *  for a session tells whose it is, the newest sign-in of the session's
 *  device. */
export async function learnKeySignIn(db: Db, userId: string, keyId: string, sessionId: string): Promise<void> {
  const now = Date.now()
  if ((learned.get(keyId) ?? 0) > now) return
  if (learned.size >= NOTED_MAX) learned.clear()
  learned.set(keyId, now + LEARN_EVERY_MS)
  const [device] = await db
    .select({ signInId: deviceSignIns.signInId })
    .from(sessions)
    .innerJoin(deviceSignIns, and(eq(deviceSignIns.deviceId, sessions.deviceId), eq(deviceSignIns.userId, userId)))
    .where(eq(sessions.id, sessionId))
    .orderBy(desc(deviceSignIns.createdAt))
    .limit(1)
  if (!device) return
  await db
    .update(apikeys)
    .set({ mintedBySignInId: device.signInId })
    .where(
      and(
        eq(apikeys.id, keyId),
        eq(apikeys.referenceId, userId),
        isNull(apikeys.mintedBySignInId),
        isNull(apikeys.mintedByKeyId),
        sql`${apikeys.id} <> ${device.signInId}`
      )
    )
}

/** Test seam. */
export function clearDeviceSignInMemory(): void {
  noted.clear()
  learned.clear()
}
