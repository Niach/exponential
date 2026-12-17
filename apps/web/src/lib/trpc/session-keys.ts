// EXP-1458: the key API of sealed session content
// (packages/domain-contract/fixtures/sealed-content.json is the spec). Each
// session tree has one X25519 keypair per epoch; its public key sits on the
// ROOT row (`sessions.seal_public_key` / `seal_epoch`, synced) and its
// secret reaches every READER install wrapped (`session_keys`, server-only).
// The server never sees a secret: it only computes who the readers are and
// hands holders the wraps still missing (automatic, no approval).
//
// READERS of a tree (`treeReaders`): the non-revoked installs of
// - the root's starter, while a member of the root's team;
// - every team member, when the root is `shared`;
// - the HOST devices row (lib/sessions/host.ts) of any session in the tree,
//   through `installs.device_id` (the executing device).
// Every procedure names an `installId` the caller owns (not revoked).
import { z } from "zod"
import { TRPCError } from "@trpc/server"
import { and, asc, eq, inArray, isNotNull, isNull, or } from "drizzle-orm"
import { router, authedProcedure, generateTxId } from "@/lib/trpc"
import { deviceCommands, devices, installs, sessionKeys, sessions, type Session } from "@/db/schema"
import { nudgeDevice } from "@/lib/trpc/devices"
import { sessionVisibleTo } from "@/lib/sessions/access"
import { teamMemberPairs } from "@/lib/auth/membership"
import { installWaits, waitingInstallIds } from "@/lib/install-approvals"
import { resolveSessionHost, sessionDeviceOwner } from "@/lib/sessions/host"
import type { Tx } from "@/lib/sessions/tx"
import { spaceOf } from "@/lib/spaces/context"
import { spaceReachCondition } from "@/lib/spaces/grant"
import { isUniqueViolation } from "@/lib/trpc/db-errors"
import {
  createTreeKeyInTx,
  loadRoot,
  lockTreeKeys,
  ownInstall,
  PUBLIC_KEY_RE,
  treeReaders,
  treeReadersMany,
  WRAPPED_RE,
  type Reader,
  type Root,
  type TreeReader,
} from "@/lib/sessions/tree-keys"
import { RESIGN_MAX_WRAPS } from "@exp/domain-contract/wrap-signature"
import { checkWrapSignatures, resignWrapsInTx, vouchesFor, wrapSignatureInput, type SignedColumns, type Vouch } from "@/lib/sessions/wrap-signatures"

export { createTreeKeyInTx, treeReaders, type TreeKeyInput, type TreeReader } from "@/lib/sessions/tree-keys"

/** The `int` columns' ceiling (contract: epochs are 1…2147483647). */
const EPOCH_MAX = 2_147_483_647
/** `pending` returns at most this many pairs per call. */
export const SESSION_KEYS_PENDING_MAX = 200
const BATCH_MAX = 500
/** `pending` resolves readers this many trees at a time (#PERF-30: a few
 *  hundred held trees, the steady state, in one pass; still bounded so one
 *  pass's `IN` lists stay far below Postgres' parameter limit). */
const PENDING_CHUNK = 500
/** #FEED-384: `pending` walks at most this many chunks per call; the next
 *  call goes on from where it stopped (`pendingCursor`). */
export const PENDING_CHUNKS_PER_PASS = 2
/** Where each holder install's next `pending` pass starts, in chunks (only
 *  past PENDING_CHUNKS_PER_PASS chunks; per process, a hint, never a check). */
const pendingCursor = new Map<string, number>()
const PENDING_CURSORS_KEPT = 10_000


const uuid = z.string().uuid()
const epoch = z.number().int().min(1).max(EPOCH_MAX)
const wrapped = z.string().regex(WRAPPED_RE, `base64url of a wrapped 32-byte secret`)

/** The wraps one install holds: rootId → epochs. */
async function heldEpochs(database: Reader, installId: string, rootIds?: string[]) {
  const where = rootIds
    ? and(eq(sessionKeys.installId, installId), inArray(sessionKeys.rootId, rootIds))
    : eq(sessionKeys.installId, installId)
  return (await database.select().from(sessionKeys).where(where)).filter(
    (row) => row.installId === installId && (!rootIds || rootIds.includes(row.rootId))
  )
}

/** #PERF-30: the roots of which one install holds a wrap (any epoch), sorted;
 *  the root ids only, not the wraps (`heldEpochs`). */
async function heldRootIds(database: Reader, installId: string, rootIds?: string[]): Promise<string[]> {
  const where = rootIds
    ? and(eq(sessionKeys.installId, installId), inArray(sessionKeys.rootId, rootIds))
    : eq(sessionKeys.installId, installId)
  const rows = await database.select({ rootId: sessionKeys.rootId, installId: sessionKeys.installId }).from(sessionKeys).where(where)
  const held = rows.filter((row) => row.installId === installId && (!rootIds || rootIds.includes(row.rootId)))
  return [...new Set(held.map((row) => row.rootId))].sort()
}

/** The `sessions` columns of a `Root` (`treeReadersMany`, `pairsFor`). */
const ROOT_COLUMNS = {
  id: sessions.id,
  teamId: sessions.teamId,
  userId: sessions.userId,
  shared: sessions.shared,
  parentId: sessions.parentId,
  sealPublicKey: sessions.sealPublicKey,
  sealEpoch: sessions.sealEpoch,
  deviceId: sessions.deviceId,
  agentId: sessions.agentId,
} satisfies Record<keyof Root, unknown>

/** One epoch's wraps of a root: who holds one, and the epoch's tree public key
 *  where a rotation kept it (null on the current epoch). */
type EpochWraps = { installs: Set<string>; publicKey: string | null }

/** Every root's wraps by epoch, one query. */
async function epochWrapsMany(database: Reader, rootIds: readonly string[]): Promise<Map<string, Map<number, EpochWraps>>> {
  const out = new Map<string, Map<number, EpochWraps>>()
  for (const rootId of rootIds) out.set(rootId, new Map())
  if (rootIds.length === 0) return out
  const rows = await database
    .select({ rootId: sessionKeys.rootId, epoch: sessionKeys.epoch, installId: sessionKeys.installId, treePublicKey: sessionKeys.treePublicKey })
    .from(sessionKeys)
    .where(inArray(sessionKeys.rootId, [...rootIds]))
  for (const row of rows) {
    const epochs = out.get(row.rootId)
    if (!epochs) continue
    const wraps = epochs.get(row.epoch) ?? { installs: new Set<string>(), publicKey: null }
    wraps.installs.add(row.installId)
    wraps.publicKey ??= row.treePublicKey ?? null
    epochs.set(row.epoch, wraps)
  }
  return out
}

type PendingPair = {
  rootId: string
  epoch: number
  publicKey: string
  targetInstallId: string
  targetX25519Public: string
  /** #EXP-1950: the target's ed25519 key, the recipient a wrap signature names. */
  targetEndpointId: string
}

/** Who reads an epoch: every reader the current one; a SUPERSEDED one
 *  (#EXP-2119) the starter and whoever holds it on another install. A reader
 *  who joined (or rejoined) after the rotation starts at the new epoch. */
function readsEpoch(
  root: Root,
  reader: TreeReader,
  keyEpoch: number,
  wraps: EpochWraps,
  readers: ReadonlyMap<string, TreeReader>
): boolean {
  if (keyEpoch === root.sealEpoch || reader.userId === root.userId) return true
  return [...wraps.installs].some((held) => readers.get(held)?.userId === reader.userId)
}

/** What `installId` should wrap on `root`: per epoch it holds (the current
 *  one first, then the superseded ones, #EXP-2119 `rotation` OLDER EPOCHS),
 *  the readers without a wrap of it. A superseded epoch whose public key the
 *  server never kept goes out with an empty one, to a holder that asks
 *  (`olderEpochs`). Nothing unless `installId` is still a reader. */
function pairsFor(
  root: Root,
  installId: string,
  readers: ReadonlyMap<string, TreeReader>,
  epochs: ReadonlyMap<number, EpochWraps>,
  olderEpochs: boolean
): PendingPair[] {
  if (root.sealEpoch === null || !root.sealPublicKey || !readers.has(installId)) return []
  const out: PendingPair[] = []
  for (const [keyEpoch, wraps] of [...epochs].sort(([a], [b]) => b - a)) {
    if (keyEpoch > root.sealEpoch || !wraps.installs.has(installId)) continue
    const publicKey = keyEpoch === root.sealEpoch ? root.sealPublicKey : (wraps.publicKey ?? ``)
    if (!publicKey && !olderEpochs) continue
    for (const reader of readers.values()) {
      if (wraps.installs.has(reader.installId) || !readsEpoch(root, reader, keyEpoch, wraps, readers)) continue
      out.push({
        rootId: root.id,
        epoch: keyEpoch,
        publicKey,
        targetInstallId: reader.installId,
        targetX25519Public: reader.x25519Public,
        targetEndpointId: reader.endpointId,
      })
    }
  }
  return out
}

/** #FEED-384: the install ids among `ids` the server lists as waiting for approval. */
async function waitingTargets(database: Reader, ids: readonly string[]): Promise<Set<string>> {
  if (ids.length === 0) return new Set()
  const rows = (await database.select().from(installs).where(inArray(installs.id, ids))).filter((row) => ids.includes(row.id) && !row.revokedAt)
  return waitingInstallIds(database, rows)
}

/** #EXP-2123 (install-trust.json `keyMaker`, a STRANDED root): the flagged
 *  roots `userId` may read (shared, its own, or on one of its devices) whose
 *  current epoch no live install that is not waiting holds a wrap of: the
 *  install that made the key waited for approval, or was removed. A fixed
 *  number of queries, whatever the count. */
export async function strandedRoots(database: Reader, userId: string): Promise<Session[]> {
  const machineIds = (await database.select({ userId: devices.userId, deviceId: devices.deviceId }).from(devices).where(eq(devices.userId, userId)))
    .filter((row) => row.userId === userId)
    .map((row) => row.deviceId)
  const flagged = (
    await database
      .select()
      .from(sessions)
      .where(
        and(
          isNotNull(sessions.sealRotateEpoch),
          isNull(sessions.parentId),
          or(eq(sessions.shared, true), eq(sessions.userId, userId), ...(machineIds.length > 0 ? [inArray(sessions.deviceId, machineIds)] : []))
        )
      )
      .orderBy(asc(sessions.id))
  ).filter(
    (root) =>
      root.parentId === null &&
      root.sealEpoch !== null &&
      root.sealRotateEpoch !== null &&
      !root.clearTree &&
      (root.shared || root.userId === userId || machineIds.includes(root.deviceId))
  )
  if (flagged.length === 0) return []
  const epochOf = new Map(flagged.map((root) => [root.id, root.sealEpoch]))
  const wraps = (
    await database
      .select({ rootId: sessionKeys.rootId, epoch: sessionKeys.epoch, installId: sessionKeys.installId })
      .from(sessionKeys)
      .where(inArray(sessionKeys.rootId, [...epochOf.keys()]))
  ).filter((row) => epochOf.get(row.rootId) === row.epoch)
  const holderIds = [...new Set(wraps.map((row) => row.installId))]
  const holders =
    holderIds.length > 0
      ? (await database.select().from(installs).where(inArray(installs.id, holderIds))).filter((row) => holderIds.includes(row.id) && !row.revokedAt)
      : []
  const waiting = await waitingInstallIds(database, holders)
  const approved = new Set(holders.filter((row) => !waiting.has(row.id)).map((row) => row.id))
  const heldByApproved = new Set(wraps.filter((row) => approved.has(row.installId)).map((row) => row.rootId))
  return flagged.filter((root) => !heldByApproved.has(root.id))
}

/** EXP-1531: the fewest ms between two holder nudges for one (install, root). */
export const MISSING_WRAP_NUDGE_MS = 10_000
const lastMissingNudge = new Map<string, number>()

/** EXP-1531: `installId` asked for roots with an epoch it holds no
 *  wrap of (#EXP-2119: a superseded one too) (a reader hit noKey): wake those trees' holder devices now so
 *  the wrap lands in seconds instead of on their next 60 s pass. Only
 *  roots the install is a reader of; throttled per (install, root). */
export async function nudgeMissingWraps(
  database: typeof import("@/db/connection").db,
  installId: string,
  rootIds: string[],
  held: { rootId: string; epoch: number }[],
  now = Date.now()
): Promise<string[]> {
  const roots = (await database.select().from(sessions).where(inArray(sessions.id, rootIds))).filter(
    (root) =>
      rootIds.includes(root.id) &&
      root.parentId === null &&
      root.sealEpoch !== null
  )
  const wrapsOf = await epochWrapsMany(database, roots.map((root) => root.id))
  const nudged: string[] = []
  for (const root of roots) {
    const key = `${installId}:${root.id}`
    if (now - (lastMissingNudge.get(key) ?? 0) < MISSING_WRAP_NUDGE_MS) continue
    const unheld = [...(wrapsOf.get(root.id) ?? [])].filter(
      ([keyEpoch]) => !held.some((row) => row.rootId === root.id && row.epoch === keyEpoch)
    )
    if (unheld.length === 0) continue
    const readers = await treeReaders(database, root)
    const reader = readers.get(installId)
    if (!reader) continue
    const missing = unheld.filter(([keyEpoch, wraps]) => readsEpoch(root, reader, keyEpoch, wraps, readers))
    if (missing.length === 0) continue
    lastMissingNudge.set(key, now)
    if (lastMissingNudge.size > 10_000) lastMissingNudge.clear()
    const holderInstalls = [...new Set(missing.flatMap(([, wraps]) => [...wraps.installs]))]
    if (holderInstalls.length === 0) continue
    const deviceRowIds = (await database.select().from(installs).where(inArray(installs.id, holderInstalls)))
      .filter((row) => holderInstalls.includes(row.id) && row.revokedAt === null && row.deviceId)
      .map((row) => row.deviceId!)
    if (deviceRowIds.length > 0) {
      const holders = (await database.select().from(devices).where(inArray(devices.id, deviceRowIds))).filter((row) =>
        deviceRowIds.includes(row.id)
      )
      for (const holder of holders) nudgeDevice(holder.userId, holder.deviceId)
    }
    nudged.push(root.id)
  }
  return nudged
}

/** #EXP-1960: the device command that keys a keyless tree (`clearTree.requestKeyCases`). */
export const TREE_KEY_COMMAND = `tree_key`

export type RequestKeyResult =
  | { state: `keyed`; epoch: number; publicKey: string }
  | { state: `clear` }
  | { state: `requested` }
  | { state: `noHost` }

/** #EXP-1960 (sealed-content.json `clearTree.requestKeyCases`): a writer that
 *  may not key `rootId` asks the tree's DEVICES to (an idle chat's device
 *  claims nothing): one `tree_key {rootId}` command per host devices row
 *  (a pending one reused) + a nudge. NOT_FOUND unless the caller may see the
 *  root (a member and `shared` or its starter) or hosts a device in it. */
export async function requestTreeKey(
  database: typeof import("@/db/connection").db,
  userId: string,
  rootId: string
): Promise<RequestKeyResult & { queued: number }> {
  const root = await loadRoot(database, rootId)
  // #EXP-1984: a personal team's owner is its member (teamMemberPairs).
  const member = (await teamMemberPairs(database, [root.teamId], [userId])).some(
    (row) => row.teamId === root.teamId && row.userId === userId
  )
  const tree = (
    await database
      .select({ id: sessions.id, rootId: sessions.rootId, deviceId: sessions.deviceId, userId: sessions.userId, teamId: sessions.teamId })
      .from(sessions)
      .where(eq(sessions.rootId, root.id))
  ).filter((row) => row.rootId === root.id)
  if (!tree.some((row) => row.id === root.id)) tree.unshift({ ...root, rootId: root.id })
  // The root's own session first, then its children's (machine, starter) pairs.
  const keys = new Map<string, (typeof tree)[number]>()
  for (const row of [...tree].sort((a, b) => (a.id === root.id ? -1 : b.id === root.id ? 1 : 0))) {
    keys.set(`${row.deviceId}\n${row.userId}`, row)
  }
  const hostRows: Array<{ id: string; userId: string; deviceId: string }> = []
  for (const key of keys.values()) {
    const host = await resolveSessionHost(key, database)
    if (!host) continue
    const rows = (await database.select().from(devices).where(and(eq(devices.deviceId, key.deviceId), eq(devices.userId, host)))).filter(
      (row) => row.deviceId === key.deviceId && row.userId === host
    )
    for (const row of rows) if (!hostRows.some((known) => known.id === row.id)) hostRows.push(row)
  }
  const visible = member && sessionVisibleTo(root, userId)
  if (!visible && !hostRows.some((row) => row.userId === userId)) throw notFoundError()
  if (root.clearTree) return { state: `clear`, queued: 0 }
  if (root.sealEpoch !== null && root.sealPublicKey) {
    return { state: `keyed`, epoch: root.sealEpoch, publicKey: root.sealPublicKey, queued: 0 }
  }
  if (hostRows.length === 0) return { state: `noHost`, queued: 0 }
  let queued = 0
  for (const row of hostRows) {
    const pending = (
      await database
        .select({ id: deviceCommands.id, deviceRowId: deviceCommands.deviceRowId, kind: deviceCommands.kind, status: deviceCommands.status, payload: deviceCommands.payload })
        .from(deviceCommands)
        .where(and(eq(deviceCommands.deviceRowId, row.id), eq(deviceCommands.kind, TREE_KEY_COMMAND), eq(deviceCommands.status, `pending`)))
    ).some((cmd) => cmd.deviceRowId === row.id && cmd.kind === TREE_KEY_COMMAND && cmd.status === `pending` && cmd.payload?.rootId === root.id)
    if (!pending) {
      await database.insert(deviceCommands).values({ deviceRowId: row.id, userId: row.userId, kind: TREE_KEY_COMMAND, payload: { rootId: root.id } })
      queued++
    }
    nudgeDevice(row.userId, row.deviceId)
  }
  return { state: `requested`, queued }
}

const notFoundError = () => new TRPCError({ code: `NOT_FOUND`, message: `Session not found` })

/** `sessionKeys.wrap` inside its transaction. */
async function writeWraps(
  tx: Tx,
  input: { installId: string; wraps: Array<{ rootId: string; epoch: number; targetInstallId: string; wrapped: string }> },
  rootIds: string[],
  /** #EXP-1950: the signed wraps' columns (`checkWrapSignatures`), by `root\nepoch\ntarget`. */
  signed: ReadonlyMap<string, SignedColumns>
): Promise<{ written: number; skipped: number }> {
  for (const rootId of rootIds) await lockTreeKeys(tx, rootId)
  const listable = new Set<string>()
  const already = new Set<string>()
  /** A superseded epoch's public key goes along on its new wraps. */
  const keyOf = new Map<string, string | null>()
  for (const rootId of rootIds) {
    let root: Session
    try {
      root = await loadRoot(tx, rootId)
    } catch {
      throw new TRPCError({ code: `FORBIDDEN`, message: `Not a pending pair` })
    }
    const epochs = (await epochWrapsMany(tx, [root.id])).get(root.id)!
    for (const pair of pairsFor(root, input.installId, await treeReaders(tx, root), epochs, true)) {
      listable.add(`${pair.rootId}\n${pair.epoch}\n${pair.targetInstallId}`)
    }
    for (const [keyEpoch, wraps] of epochs) {
      keyOf.set(`${root.id}\n${keyEpoch}`, wraps.publicKey)
      if (!wraps.installs.has(input.installId)) continue
      for (const done of wraps.installs) already.add(`${root.id}\n${keyEpoch}\n${done}`)
    }
  }
  const seen = new Set<string>()
  const toWrite: typeof input.wraps = []
  let skipped = 0
  for (const wrap of input.wraps) {
    const key = `${wrap.rootId}\n${wrap.epoch}\n${wrap.targetInstallId}`
    if (seen.has(key)) {
      throw new TRPCError({ code: `BAD_REQUEST`, message: `One wrap per pair` })
    }
    seen.add(key)
    if (already.has(key)) {
      skipped++
    } else if (listable.has(key)) {
      toWrite.push(wrap)
    } else {
      throw new TRPCError({ code: `FORBIDDEN`, message: `Not a pending pair` })
    }
  }
  let written = 0
  for (const wrap of toWrite) {
    try {
      await tx.insert(sessionKeys).values({
        rootId: wrap.rootId,
        epoch: wrap.epoch,
        installId: wrap.targetInstallId,
        wrapped: wrap.wrapped,
        createdByInstallId: input.installId,
        treePublicKey: keyOf.get(`${wrap.rootId}\n${wrap.epoch}`) ?? null,
        ...signed.get(`${wrap.rootId}\n${wrap.epoch}\n${wrap.targetInstallId}`),
      })
      written++
    } catch (err) {
      // Another holder wrapped the same pair concurrently.
      if (!isUniqueViolation(err)) throw err
      skipped++
    }
  }
  return { written, skipped }
}

export const sessionKeysRouter = router({
  /** A tree's first key (epoch 1) or a rotation (`seal_epoch + 1`, by the
   *  starter or the executing device, by any reader while the root is due),
   *  with wraps for readers. */
  create: authedProcedure
    .input(
      z.object({
        rootId: uuid,
        installId: uuid,
        epoch,
        publicKey: z.string().regex(PUBLIC_KEY_RE, `base64url of 32 bytes`),
        wraps: z.array(z.object({ installId: uuid, wrapped, signature: wrapSignatureInput })).min(1).max(BATCH_MAX),
      })
    )
    .mutation(({ ctx, input }) =>
      ctx.db.transaction(async (tx) => {
        const created = await createTreeKeyInTx(tx, ctx.session.user.id, input)
        const txid = await generateTxId(tx)
        return { ...created, txid }
      })
    ),

  /** The wraps this install holds (every epoch: old ciphertext stays readable). */
  mine: authedProcedure
    .input(z.object({ installId: uuid, rootIds: z.array(uuid).max(BATCH_MAX).optional() }))
    .query(async ({ ctx, input }) => {
      await ownInstall(ctx.db, ctx.session.user.id, input.installId)
      if (input.rootIds?.length === 0) return []
      const rows = await heldEpochs(ctx.db, input.installId, input.rootIds)
      if (input.rootIds) void nudgeMissingWraps(ctx.db, input.installId, input.rootIds, rows).catch(() => {})
      // #EXP-1950: who signed each wrap (both null = unsigned, an older build made it).
      return rows.map((row) => ({
        rootId: row.rootId,
        epoch: row.epoch,
        wrapped: row.wrapped,
        signature: row.signature,
        signerEndpointId: row.signerEndpointId,
      }))
    }),

  /** Readers still missing a wrap of an epoch this install holds (the current
   *  one, #EXP-2119 and superseded ones). #EXP-1941 `rootIds`: only these trees: one
   *  pass over every tree answers at most the limit, sorted by root id, so
   *  the pair a call waits for (a new install on ONE root) may not be in it. */
  pending: authedProcedure
    .input(
      z.object({
        installId: uuid,
        rootIds: z.array(uuid).max(BATCH_MAX).optional(),
        limit: z.number().int().min(1).max(SESSION_KEYS_PENDING_MAX).default(SESSION_KEYS_PENDING_MAX),
        /** #EXP-2119: this holder wraps a superseded epoch whose public key the server does not know. */
        olderEpochs: z.boolean().default(false),
      })
    )
    .query(async ({ ctx, input }) => {
      await ownInstall(ctx.db, ctx.session.user.id, input.installId)
      if (input.rootIds?.length === 0) return []
      const rootIds = await heldRootIds(ctx.db, input.installId, input.rootIds)
      if (rootIds.length === 0) return []
      // #PERF-6: only the trees of which this install holds an epoch, their
      // readers and wraps fetched per chunk in a fixed number of queries.
      // #PERF-30: only the columns the readers rule reads (never the digest).
      const roots = (await ctx.db.select(ROOT_COLUMNS).from(sessions).where(inArray(sessions.id, rootIds)))
        .filter(
          (root) =>
            rootIds.includes(root.id) &&
            root.parentId === null &&
            root.sealEpoch !== null &&
            !!root.sealPublicKey
        )
        .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
      // #FEED-384: pairs for an install that WAITS for approval go last.
      // Every holder refuses those (install-trust.json R4), so they stay
      // pending; ranked by root id alone, a few hundred trees' pairs for one
      // new install filled every page, and no other reader got a wrap until
      // it was approved (mint's desktop missed a MacBook tree's key for hours).
      // Only the order changes: the same pairs, the same checks. One pass
      // walks at most PENDING_CHUNKS_PER_PASS chunks; a pass that ran out of
      // them before its page filled hands the next pass the chunks after
      // them (`pendingCursor`), so a backlog of waiting pairs is never walked
      // whole on one call, and every tree is still reached in turn.
      const ready: PendingPair[] = []
      const later: PendingPair[] = []
      const chunks = Math.ceil(roots.length / PENDING_CHUNK)
      const rotating = chunks > PENDING_CHUNKS_PER_PASS
      const start = rotating ? (pendingCursor.get(input.installId) ?? 0) % chunks : 0
      // Per pass: a target classified once is never queried again.
      const waitingOf = new Map<string, boolean>()
      let walked = 0
      while (walked < Math.min(chunks, PENDING_CHUNKS_PER_PASS) && ready.length < input.limit) {
        const at = ((start + walked) % chunks) * PENDING_CHUNK
        walked += 1
        const chunk = roots.slice(at, at + PENDING_CHUNK)
        const readersOf = await treeReadersMany(ctx.db, chunk)
        const wrapsOf = await epochWrapsMany(ctx.db, chunk.map((root) => root.id))
        const pairs: PendingPair[] = []
        for (const root of chunk) {
          pairs.push(...pairsFor(root, input.installId, readersOf.get(root.id)!, wrapsOf.get(root.id)!, input.olderEpochs))
        }
        const unknown = [...new Set(pairs.map((pair) => pair.targetInstallId))].filter((target) => !waitingOf.has(target))
        const waiting = await waitingTargets(ctx.db, unknown)
        for (const target of unknown) waitingOf.set(target, waiting.has(target))
        for (const pair of pairs) {
          if (waitingOf.get(pair.targetInstallId)) {
            if (later.length < input.limit) later.push(pair)
          } else if (ready.length < input.limit) ready.push(pair)
        }
      }
      if (rotating && ready.length < input.limit) {
        if (pendingCursor.size >= PENDING_CURSORS_KEPT) pendingCursor.clear()
        pendingCursor.set(input.installId, (start + walked) % chunks)
      }
      return [...ready, ...later].slice(0, input.limit)
    }),

  /** #EXP-1951 (sealed-content.json `rotation`): the roots this install
   *  rotates now: flagged (`seal_rotate_epoch`: a reader was dropped), their
   *  current epoch held by this install, which still reads them. `epoch` =
   *  the one to supersede (`create {epoch + 1}`). #EXP-2123 (install-trust.json
   *  `keyMaker`): nothing for an install that waits for approval; and each
   *  STRANDED root this install reads (`stranded: true`: no approved reader
   *  holds its current epoch), which it rotates without the old secret. */
  due: authedProcedure
    .input(z.object({ installId: uuid, limit: z.number().int().min(1).max(SESSION_KEYS_PENDING_MAX).default(SESSION_KEYS_PENDING_MAX) }))
    .query(async ({ ctx, input }) => {
      const install = await ownInstall(ctx.db, ctx.session.user.id, input.installId)
      if (await installWaits(ctx.db, install)) return []
      const rows = await ctx.db
        .select({ root: sessions })
        .from(sessionKeys)
        .innerJoin(sessions, and(eq(sessions.id, sessionKeys.rootId), eq(sessions.sealEpoch, sessionKeys.epoch)))
        .where(and(eq(sessionKeys.installId, input.installId), isNotNull(sessions.sealRotateEpoch), isNull(sessions.parentId)))
        .orderBy(asc(sessions.id))
        .limit(input.limit)
      const roots = rows.map((row) => row.root).filter((root) => root.sealEpoch !== null && root.sealRotateEpoch !== null && !root.clearTree)
      const stranded = (await strandedRoots(ctx.db, ctx.session.user.id)).filter((root) => !roots.some((held) => held.id === root.id))
      const readersOf = await treeReadersMany(ctx.db, [...roots, ...stranded])
      const reads = (root: Session) => readersOf.get(root.id)?.has(input.installId)
      return [
        ...roots.filter(reads).map((root): { rootId: string; epoch: number; stranded?: true } => ({ rootId: root.id, epoch: root.sealEpoch! })),
        ...stranded.filter(reads).map((root) => ({ rootId: root.id, epoch: root.sealEpoch!, stranded: true as const })),
      ].slice(0, input.limit)
    }),

  /** Wraps for pairs `pending` lists. A pair another holder wrapped
   *  meanwhile is skipped; any other pair refuses the whole batch. */
  wrap: authedProcedure
    .input(
      z.object({
        installId: uuid,
        wraps: z
          .array(z.object({ rootId: uuid, epoch, targetInstallId: uuid, wrapped, signature: wrapSignatureInput }))
          .min(1)
          .max(SESSION_KEYS_PENDING_MAX),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const signed = await checkWrapSignatures(ctx.db, ctx.session.user.id, input)
      await ownInstall(ctx.db, ctx.session.user.id, input.installId)
      const rootIds = [...new Set(input.wraps.map((wrap) => wrap.rootId))].sort()
      // #EXP-1951: under the trees' key locks, in one transaction: a reader
      // dropped meanwhile (`dropNonReaderKeysInTx`) is never wrapped for late.
      return ctx.db.transaction((tx) => writeWraps(tx, input, rootIds, signed))
    }),

  /** #EXP-1950 decision (c) (wrap-signature.json `resign`): a holder of a
   *  root's current epoch replaces each reader's UNSIGNED wrap of it with
   *  its own signed one; a signed row is never touched. */
  resign: authedProcedure
    .input(
      z.object({
        installId: uuid,
        wraps: z
          .array(z.object({ rootId: uuid, epoch, installId: uuid, wrapped, signature: z.string().min(1).max(128) }))
          .min(1)
          .max(RESIGN_MAX_WRAPS),
      })
    )
    .mutation(({ ctx, input }) => ctx.db.transaction((tx) => resignWrapsInTx(tx, ctx.session.user.id, input))),

  /** #EXP-1960: a keyless tree this install may not key: its devices key it. */
  requestKey: authedProcedure
    .input(z.object({ rootId: uuid }))
    .mutation(async ({ ctx, input }): Promise<RequestKeyResult> => {
      const { queued: _queued, ...result } = await requestTreeKey(ctx.db, ctx.session.user.id, input.rootId)
      return result
    }),

  /** The current key of each keyed root the caller may read or send to
   *  (keyless and invisible roots are omitted). */
  publicKeys: authedProcedure
    .input(z.object({ rootIds: z.array(uuid).min(1).max(BATCH_MAX) }))
    .query(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      // #EXP-2161: through a member space, its trees and the chats its
      // Assistant started (it seals to them), no other.
      const space = spaceOf(userId)
      const rows = (
        await ctx.db
          .select()
          .from(sessions)
          .where(and(inArray(sessions.id, input.rootIds), ...(space ? [spaceReachCondition(space)] : [])))
      ).filter(
        (row) => input.rootIds.includes(row.id) && row.parentId === null && row.sealPublicKey && row.sealEpoch !== null
      )
      if (rows.length === 0) return []
      // #EXP-1984: the root teams the caller belongs to, their personal team included.
      const teams = new Set(
        (await teamMemberPairs(ctx.db, [...new Set(rows.map((row) => row.teamId))], [userId]))
          .filter((row) => row.userId === userId)
          .map((row) => row.teamId)
      )
      const out: Array<{ rootId: string; epoch: number; publicKey: string; vouch: Vouch | null }> = []
      for (const row of rows) {
        const readable = teams.has(row.teamId) && sessionVisibleTo(row, userId)
        // The host of the tree's device acts as its sessions (MCP principal).
        const principal = !readable && (await sessionDeviceOwner(row, ctx.db)) === userId
        if (readable || principal) out.push({ rootId: row.id, epoch: row.sealEpoch!, publicKey: row.sealPublicKey!, vouch: null })
      }
      // #EXP-1950: a signed wrap of that epoch vouches for the key (`acceptVouch`).
      const vouches = await vouchesFor(ctx.db, out.map((key) => ({ id: key.rootId, sealEpoch: key.epoch })))
      return out.map((key) => ({ ...key, vouch: vouches.get(key.rootId) ?? null }))
    }),
})
