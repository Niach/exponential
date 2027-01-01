import { TRPCError } from "@trpc/server"
import type { MessageCard } from "@exp/db-schema/domain"
import { and, asc, desc, eq, gte, inArray, isNull, ne, sql, type SQL } from "drizzle-orm"
import { KILL_REASON_DELETED } from "@exp/domain-contract/held-gone"
import { isPersistent } from "@exp/domain-contract/session-kind"
import { keysCheckedAtEnd } from "@/db/foreign-keys"
import { db } from "@/db/connection"
import { agents, attachments, devices, deviceSignIns, installs, messages, sessions, users, type Session } from "@/db/schema"
import { agentOnDevice } from "@/lib/agents/runner-sql"
import { generateTxId } from "@/lib/trpc"
import { emitEventInTx } from "@/lib/events"
import { emitsSessionEnded } from "@exp/emcp/events"
import { assertCanSteer, loadSessionForUser, sessionVisibleTo } from "@/lib/sessions/access"
import { getTeamMember } from "@/lib/auth/membership"
import type { TaskFailure } from "@/lib/sessions/task-watchers"
import { busListeners, busReport, closeAskMirrorsOf, forgetWatched, REPORT_REASONS, type ListenerCopy, type ReportEndReason } from "@/lib/sessions/bus"
import { lockSessionRows, lockTreeRows } from "@/lib/sessions/locks"
import { isSealedBody, validSealedCard } from "@/lib/sessions/sealed"
import { insertMessage, postAgentMessage, postMovedMessage, postSystemCard } from "@/lib/sessions/messages"
import type { Db, Tx } from "@/lib/sessions/tx"
import { treeIsKeyed } from "@/lib/sessions/send"
import { hostedByCondition, hostRowCondition, resolveSessionHost, sessionDeviceOwner } from "@/lib/sessions/host"
import { getSteerRelayConfig, relayPostInterrupt, relayPostKill } from "@/lib/steer"
import { contract } from "@exp/domain-contract"
import { endLine, endProcessGoneText, endSparedText, type EndActor, type EndCause } from "@exp/eagent/copy"
import { sparedOnEnd } from "@exp/eagent/spare"
import { sessionEndReason, type SessionEndBase } from "@exp/eagent/end-reason"
import type { SessionEndReason } from "@exp/db-schema/domain"
import { resolveSessionAccounts } from "@/lib/sessions/tree"
import { trainEdge } from "@/lib/merge-train/edge"
import { parkOnOpenPullRequests, type Parked } from "@/lib/sessions/park"
import { hostedKillReason, KILL_REASON_MAX, KILL_REASONS } from "@/lib/sessions/end-reasons"

// EXP-1291/NEW-1: the session lifecycle — queued → running ⇄ idle → ended.
// Merging ends nothing; a session ends only explicitly (End, the agent's
// own `sessions_end`, the consent behind a hosted run going away) or when
// its process is gone. A root's End ends its whole tree, deepest first,
// each child reporting into its parent (and watchers) through the bus
// before its row ends; a child's End ends only its subtree. #EXP-2335: an
// End spares what is WORKING below it (eagent tree.json END) and every
// row it ends says who ended it and why (its end line). Stop
// interrupts the running TURN and leaves the session live. The DB row is
// the durable signal (the device watches its sessions over Electric); the
// relay frames (down the device's control socket) only kill latency. What
// stalls is the watchdog's business.

/** One session's kill, as the relay routes it. */
export interface KillTarget {
  id: string
  deviceId: string
  hostUserId: string
}

/** The kills of these sessions: each goes down the control socket of the
 *  session's device, under its host account (`sessionDeviceOwner`: the host
 *  row, else the starter), resolved for every id in ONE query. A row naming
 *  no device is skipped, and so is a CLI subagent row (#EXP-1731: no process
 *  of its own, its parent's runs it). Live rows first. */
async function killTargets(exec: Db, where: SQL): Promise<KillTarget[]> {
  return exec
    .select({
      id: sessions.id,
      deviceId: sessions.deviceId,
      hostUserId: sql<string>`COALESCE((SELECT h.user_id FROM ${devices} h WHERE ${hostRowCondition(`h`)} LIMIT 1), ${sessions.userId})`,
    })
    .from(sessions)
    .where(and(where, isNull(sessions.subagentKey), ne(sessions.deviceId, ``)))
    .orderBy(sql`${sessions.status} = 'ended'`, desc(sessions.updatedAt))
}

/** #EXP-2138 (held-gone.json THE SIGNAL): a delete's kill targets, read in
 *  its transaction BEFORE the rows go. */
export const treeKillTargets = (tx: Db, rootIds: string[]): Promise<KillTarget[]> =>
  rootIds.length === 0 ? Promise.resolve([]) : killTargets(tx, inArray(sessions.rootId, rootIds))
export const teamKillTargets = (tx: Db, teamId: string): Promise<KillTarget[]> =>
  killTargets(tx, eq(sessions.teamId, teamId))

/** What runs on the person's computers, but the one `keepSignInId` is on. */
export const signedOutKillTargets = (tx: Db, userId: string, keepSignInId: string | null): Promise<KillTarget[]> =>
  killTargets(
    tx,
    and(
      ne(sessions.status, `ended`),
      hostedByCondition(userId),
      keepSignInId
        ? sql`NOT EXISTS (SELECT 1 FROM ${deviceSignIns} d WHERE d.user_id = ${userId} AND d.device_id = ${sessions.deviceId} AND d.sign_in_id = ${keepSignInId})
          AND NOT EXISTS (SELECT 1 FROM ${installs} i JOIN ${devices} v ON v.id = i.device_id
            WHERE i.user_id = ${userId} AND i.sign_in_id = ${keepSignInId} AND i.revoked_at IS NULL AND v.device_id = ${sessions.deviceId})`
        : undefined
    )!
  )

/** Kills sent at once, and how long a whole fan-out may take. */
const KILL_CHUNK = 25
const KILL_FAN_OUT_MS = 10_000

/** #EXP-2335: every kill names its path (`reason`, end-reasons.ts), clipped
 *  to what the relay forwards. */
async function relayKills(targets: readonly KillTarget[], reason: string): Promise<void> {
  const config = getSteerRelayConfig()
  if (!config) return
  reason = reason.slice(0, KILL_REASON_MAX)
  const until = Date.now() + KILL_FAN_OUT_MS
  for (let i = 0; i < targets.length && Date.now() < until; i += KILL_CHUNK) {
    await Promise.all(
      targets
        .slice(i, i + KILL_CHUNK)
        .map((row) => relayPostKill(config, row.id, { userId: row.hostUserId, deviceId: row.deviceId }, undefined, reason))
    )
  }
}

/** Best-effort relay kills for rows already flipped to ended. #EXP-2335:
 *  `reasons` (REQUIRED) = the kills' short reason, one for all or one per
 *  id (end-reasons.ts; the relay caps it at 32 chars; never `deleted`,
 *  which makes a device drop what it holds). An id a map misses is `ended`. */
export async function relayKillSessionsBestEffort(
  sessionIds: readonly string[],
  reasons: string | ReadonlyMap<string, string>
): Promise<void> {
  if (sessionIds.length === 0 || !getSteerRelayConfig()) return
  const targets = await killTargets(db, inArray(sessions.id, [...sessionIds]))
  if (typeof reasons === `string`) return relayKills(targets, reasons)
  // One fan-out per reason (an End has two: its named row and the rest).
  const byReason = new Map<string, KillTarget[]>()
  for (const target of targets) {
    const reason = reasons.get(target.id) ?? `ended`
    byReason.set(reason, [...(byReason.get(reason) ?? []), target])
  }
  for (const [reason, group] of byReason) await relayKills(group, reason)
}

/** #EXP-2335: the kill reasons of an End's rows: `ended` for the named
 *  session, `ended-with-<id8>` for a row that ended along with it. */
export function endKillReasons(topId: string, endedIds: readonly string[]): Map<string, string> {
  return new Map(endedIds.map((id) => [id, id === topId ? `ended` : `ended-with-${topId.slice(0, 8)}`]))
}

/** #EXP-2161: the kills of sessions whose device row is gone by now (read
 *  in its transaction, `treeKillTargets`). Best-effort. #EXP-2335: `reason`
 *  is required (end-reasons.ts). */
export async function relayKillTargets(targets: readonly KillTarget[], reason: string): Promise<void> {
  await relayKills(targets, reason)
}

/** #EXP-2138: tell the devices their sessions were DELETED (after commit):
 *  each ends what it runs and asks `sessions.heldGone` before it removes
 *  anything. Best-effort, a missed one is the device's 24 h rule. */
export async function relayKillDeletedBestEffort(targets: readonly KillTarget[]): Promise<void> {
  await relayKills(targets, KILL_REASON_DELETED)
}

type TreeRow = Pick<Session, `id` | `parentId` | `depth` | `agentId`>
/** #EXP-2335: what an End reads to spare the working rows. */
type SubtreeRow = TreeRow & Pick<Session, `busy` | `subagentKey`>

/** The session and every live descendant (a root = its whole tree),
 *  deepest first. */
async function liveSubtree(tx: Tx, session: Pick<Session, `id` | `parentId`>): Promise<SubtreeRow[]> {
  const fields = {
    id: sessions.id,
    parentId: sessions.parentId,
    depth: sessions.depth,
    agentId: sessions.agentId,
    busy: sessions.busy,
    subagentKey: sessions.subagentKey,
  }
  if (session.parentId === null) {
    return tx
      .select(fields)
      .from(sessions)
      .where(and(eq(sessions.rootId, session.id), ne(sessions.status, `ended`)))
      .orderBy(desc(sessions.depth), asc(sessions.createdAt))
  }
  const result = await tx.execute(sql`
    WITH RECURSIVE sub(id) AS (
      SELECT id FROM sessions WHERE id = ${session.id}
      UNION ALL
      SELECT s.id FROM sessions s JOIN sub ON s.parent_id = sub.id
    )
    SELECT s.id, s.parent_id AS "parentId", s.depth, s.agent_id AS "agentId",
      s.busy, s.subagent_key AS "subagentKey"
    FROM sessions s JOIN sub ON sub.id = s.id
    WHERE s.status <> 'ended'
    ORDER BY s.depth DESC, s.created_at ASC
  `)
  return result.rows as unknown as SubtreeRow[]
}

/** Flips rows to ended (never a persistent one: an agent's conversation,
 *  session-kind.json). Returns the ids it ended. */
export async function markEnded(tx: Tx, ids: string[], base: SessionEndBase = `stopped`): Promise<string[]> {
  if (ids.length === 0) return []
  const now = new Date()
  const live = and(inArray(sessions.id, ids), ne(sessions.status, `ended`), isNull(sessions.agentId))
  // #EXP-2583 (eagent end-reasons.json): the row's wall, flag and login as it
  // ends name why, over the end path's `base`.
  const rows = await tx
    .select({
      id: sessions.id,
      blocked: sessions.blocked,
      deviceId: sessions.deviceId,
      userId: sessions.userId,
      teamId: sessions.teamId,
      cli: sessions.cli,
      account: sessions.account,
    })
    .from(sessions)
    .where(live)
  if (rows.length === 0) return []
  const accounts = await resolveSessionAccounts(rows)
  const byReason = new Map<SessionEndReason, string[]>()
  for (const row of rows) {
    const reason = sessionEndReason({
      base,
      blockedKind: row.blocked?.kind ?? null,
      accountHealth: accounts.get(row.id)?.accountHealth ?? null,
    })
    byReason.set(reason, [...(byReason.get(reason) ?? []), row.id])
  }
  const endedIds: string[] = []
  for (const [endReason, group] of byReason) {
    const ended = await tx
      .update(sessions)
      .set({ status: `ended`, endedAt: now, endReason, busy: false, background: false, needsInput: false, blocked: null, updatedAt: now })
      .where(and(inArray(sessions.id, group), ne(sessions.status, `ended`), isNull(sessions.agentId)))
      .returning({ id: sessions.id })
    endedIds.push(...ended.map((row) => row.id))
  }
  await closeAskMirrorsOf(tx, endedIds, now)
  return endedIds
}

/**
 * Ends `rows` (deepest first, as `liveSubtree` orders them): each row that
 * flips posts its `session_ended` card and reports into its parent and
 * watchers (the bus), `summary` on the named session only. #EXP-2335: under
 * an End (`cause`) a row without its own summary first gets its END LINE
 * (who ended it and why, where its work is: eagent tree.json END), a server
 * line its report carries too. Returns the ended ids.
 */
export async function endRowsInTx(
  tx: Tx,
  rows: readonly TreeRow[],
  named?: {
    id: string
    summary?: string | null
    /** EXP-1458: the device-built sealed report card and its per-tree copies. */
    sealedReport?: { card: MessageCard; copies?: readonly ListenerCopy[] } | null
  } | null,
  /** #NEW-147: why every row ends without its own report (emcp tasks.json `failures`). */
  failure?: TaskFailure | null,
  /** #EXP-2335: the End behind these rows (who, which session, why). */
  cause?: EndCause | null,
  /** #EXP-2335: an end that is no End (its process went away): this line
   *  names the cause on each row without its own summary (not a subagent);
   *  unlike `cause`'s, the row's report stays its own. */
  ownLine?: string | null,
  /** #EXP-2583: the end path's reason for rows without a report of their
   *  own (default: a person's or parent's End = `stopped`, a process gone =
   *  `gone`); the named row with its own report ends `done`. */
  base?: SessionEndBase
): Promise<string[]> {
  const endedIds: string[] = []
  for (const row of rows) {
    if (isPersistent(row)) continue
    const own_ = named?.id === row.id ? named : null
    const reported = !!own_ && (!!own_.sealedReport || !!own_.summary?.trim() || !!cause?.summarySealed)
    const ended = await markEnded(tx, [row.id], base ?? (reported ? `done` : ownLine ? `gone` : `stopped`))
    if (ended.length === 0) continue
    endedIds.push(row.id)
    const [endedRow] = await tx
      .select({
        teamId: sessions.teamId,
        rootId: sessions.rootId,
        title: sessions.title,
        branch: sessions.branch,
        shared: sessions.shared,
        userId: sessions.userId,
        subagentKey: sessions.subagentKey,
      })
      .from(sessions)
      .where(eq(sessions.id, row.id))
      .limit(1)
    const own = named?.id === row.id ? named : null
    // A summary a keyed tree dropped still counts as said (its caller gets
    // SUMMARY_DROPPED_WARNING); a subagent row reports nowhere.
    const said = !!own && (!!own.sealedReport || !!own.summary?.trim() || !!cause?.summarySealed)
    const line =
      cause && !said && endedRow && endedRow.subagentKey === null
        ? endLine({ id: row.id, branch: endedRow.branch }, cause)
        : null
    if (line) await postMovedMessage(tx, row.id, line)
    else if (ownLine && !said && endedRow?.subagentKey === null) {
      await postMovedMessage(tx, row.id, ownLine)
    }
    await postSystemCard(tx, row.id, { kind: `event`, event: `session_ended`, sessionId: row.id })
    await busReport(tx, row, line ?? own?.summary ?? null, line ? null : (own?.sealedReport ?? null), failure)
    // NEW-2: the builtin `session.ended` event. #EXP-1409: the row syncs
    // to the whole team, so a PRIVATE session's carries its ids only (its
    // title is often the prompt); the full payload reaches only a trigger
    // firing whose readers may see the session (`askHidden`).
    // #EXP-2671 (@exp/emcp events.json): a mirrored subagent row emits
    // none: it revives whenever its CLI resumes the subagent and ends again,
    // and each end woke every `session.ended` listener once more.
    if (endedRow && emitsSessionEnded(endedRow)) {
      // #EXP-1409: rootId first, the order migration 0200 and
      // `private-lines.ts` print, so a neutralised firing matches a fresh one.
      const ids = { rootId: endedRow.rootId, sessionId: row.id }
      const full = { ...ids, title: endedRow.title, branch: endedRow.branch }
      await emitEventInTx(tx, {
        teamId: endedRow.teamId,
        name: `session.ended`,
        payload: endedRow.shared ? full : ids,
        ...(endedRow.shared ? {} : { privateDetail: { origin: endedRow, payload: full } }),
        emittedBy: { server: true },
      })
    }
  }
  await forgetWatched(tx, endedIds)
  return endedIds
}

/** Whether the session's host device heartbeat within the contract's
 *  online window (`devices.last_seen_at`). FEED-148: the resolved host's
 *  row only, never a decoy row naming the same machine. */
export async function sessionDeviceOnline(
  session: Pick<Session, `deviceId` | `userId` | `teamId`>,
  now: Date = new Date()
): Promise<boolean> {
  const since = new Date(now.getTime() - contract.device.onlineWindowSeconds * 1000)
  const host = await resolveSessionHost(session)
  if (!host) return false
  const [row] = await db
    .select({ id: devices.id })
    .from(devices)
    .where(and(eq(devices.deviceId, session.deviceId), eq(devices.userId, host), eq(devices.signedOut, false), gte(devices.lastSeenAt, since)))
    .limit(1)
  return !!row
}

/** Stop: interrupt the current turn. A session that never started (queued)
 *  simply never starts. The row write gives the caller its txid. #FEED-85: a
 *  live row whose device is OFFLINE has no turn to interrupt and nobody to
 *  clear its state: Stop frees it (idle, not busy) so a message resumes it
 *  once the device is back. */
export async function stopSession(args: {
  userId: string
  sessionId: string
}): Promise<{ txid: number; delivered: boolean }> {
  const session = await loadSessionForUser(args.userId, args.sessionId)
  await assertCanSteer(args.userId, session)
  const live = session.status === `running` || session.status === `idle`
  const ghost = live && !(await sessionDeviceOnline(session))
  // EXP-1413: an interrupted busy turn stamps `stopped_at` until the
  // session works again (`sessions.report`). Stopping requested work that
  // never started merges nothing either: no edge here. `busy` is read IN
  // the write (the row's own value): a Stop landing after the turn ended
  // by itself stamps nothing, else it would hold the merge until the next
  // turn for no interruption at all.
  const stopped = live
    ? { stoppedAt: sql`CASE WHEN ${sessions.busy} THEN now() ELSE ${sessions.stoppedAt} END` }
    : {}
  // #EXP-2335: a Stop that ends a session that never started says who.
  const unstarted = session.status === `queued` && !session.startedAt && !isPersistent(session)
  const cause: EndCause | null = unstarted
    ? { top: { id: session.id, title: session.title }, actor: await personActor(args.userId) }
    : null
  let endedIds: string[] = []
  const txid = await db.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    // A re-queued session keeps `started_at`: Stop never ends a session
    // that already ran.
    if (unstarted) {
      endedIds = await endRowsInTx(tx, [session], null, `killed`, cause)
    } else if (ghost) {
      await tx
        .update(sessions)
        .set({ status: `idle`, busy: false, background: false, ...stopped, updatedAt: new Date() })
        .where(and(eq(sessions.id, session.id), ne(sessions.status, `ended`)))
    } else {
      await tx
        .update(sessions)
        .set({ ...stopped, updatedAt: new Date() })
        .where(and(eq(sessions.id, session.id), ne(sessions.status, `ended`)))
    }
    return txid
  })
  // Its device may have claimed it meanwhile: the kill names why.
  if (endedIds.length > 0) await relayKillSessionsBestEffort(endedIds, KILL_REASONS.stoppedUnstarted)
  // Chats: `delivered` = the device got the interrupt; a queued, ghost,
  // ended or idle (not busy) session has nothing to deliver (true).
  if (session.status === `queued` || session.status === `ended` || ghost) return { txid, delivered: true }
  const config = getSteerRelayConfig()
  if (!config) return { txid, delivered: !session.busy }
  if (!session.deviceId) return { txid, delivered: !session.busy }
  const { delivered } = await relayPostInterrupt(config, session.id, {
    userId: await sessionDeviceOwner(session),
    deviceId: session.deviceId,
  })
  return { txid, delivered: delivered || !session.busy }
}

/** EXP-1458: a sealed report (and every copy) is a `report` card envelope
 *  carrying clear fields only. */
function checkSealedReport(
  card: Record<string, unknown>,
  copies?: ReadonlyArray<{ rootId: string; card: Record<string, unknown> }>
): { card: MessageCard; copies: ListenerCopy[] } {
  for (const each of [card, ...(copies ?? []).map((copy) => copy.card)]) {
    if (each.kind !== `report` || !validSealedCard(each)) {
      throw new TRPCError({ code: `BAD_REQUEST`, message: `Invalid encrypted report` })
    }
  }
  return {
    card: card as MessageCard,
    copies: (copies ?? []).map((copy) => ({ rootId: copy.rootId, card: copy.card as MessageCard })),
  }
}

/** End: explicit and final (agents refuse: they idle, or are deleted). A
 *  root ends its tree deepest first, every child reporting into its parent
 *  before it goes; #EXP-2335: except a working descendant and the chain
 *  above it (`sparedIds`), told to finish, push and end itself. `summary` =
 *  the session's closing agent message (MCP `sessions_end`). */
/** #FEED-192: the `warning` of an end whose plaintext summary was dropped. */
export const SUMMARY_DROPPED_WARNING = `Ended. This chat is end-to-end encrypted, so the summary sent in clear was not stored.`

export async function endSession(args: {
  userId: string
  sessionId: string
  summary?: string | null
  /** EXP-1458: the report card the device built and sealed to the tree
   *  (`{kind: report, sessionId, status, final, summary}`), and its copies
   *  sealed to each listening tree (`sessions.listeners`). */
  sealedReport?: Record<string, unknown> | null
  reportCopies?: ReadonlyArray<{ rootId: string; card: Record<string, unknown> }>
  /** #NEW-147: a person ended it (`killed`): its MCP tasks fail. */
  failure?: TaskFailure | null
  /** #EXP-2335: who ends it, as its end lines say (MCP: the calling
   *  session); none = the person `userId`. */
  endedBy?: EndActor | null
  /** #EXP-2587: the CALLING session (an MCP end from a session): its own
   *  kill waits `SELF_END_KILL_GRACE_MS`, so its end call answers before
   *  its run is torn down. */
  caller?: string | null
}): Promise<{ txid: number; endedIds: string[]; sparedIds: string[]; summaryDropped: boolean; parked?: Parked }> {
  const sealedReport = args.sealedReport ? checkSealedReport(args.sealedReport, args.reportCopies) : null
  const session = await loadSessionForUser(args.userId, args.sessionId)
  await assertCanSteer(args.userId, session)
  if (isPersistent(session)) {
    // #EXP-1849: an app's root is its agent's conversation now; an older
    // client still ends it when the member leaves the editor: a no-op.
    if (session.appId && session.parentId === null) {
      return { txid: await db.transaction((tx) => generateTxId(tx)), endedIds: [], sparedIds: [], summaryDropped: false }
    }
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `An agent's conversation never ends; delete the agent in Settings → Agents`,
    })
  }
  const actor = args.endedBy ?? (await personActor(args.userId))
  const result = await db.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    // EXP-1458: a sealed tree's closing words ride the sealed report only.
    // #FEED-192: ending never needs an encrypted body: a plaintext summary
    // into a keyed tree is dropped (it must not sit on the server in clear)
    // and the session still ends, whoever asked, from wherever.
    const closing = args.summary?.trim()
    const live = session.status !== `ended`
    const summaryDropped =
      !sealedReport && live && !!closing && !isSealedBody(closing) && (await treeIsKeyed(tx, session.rootId))
    // #ERR-5: the closing words, every End and every report below write
    // the subtree, its parent and the named session's watchers: all of them
    // locked first, ancestors first (a child's reply racing this End took
    // the child's rows, then the parent's: the opposite order deadlocked).
    const subtree = await liveSubtree(tx, session)
    const listeners = await busListeners(tx, session)
    await lockSessionRows(tx, [
      session.id,
      session.parentId,
      ...subtree.map((row) => row.id),
      ...listeners.map((listener) => listener.id),
    ])
    // #FEED-313: a sealed report reaches its listeners only: beside it the
    // device sends the summary sealed as a body too, so the session's own
    // chat says why it ended (a plaintext one never joins a sealed report).
    const closingLine = sealedReport && closing && !isSealedBody(closing) ? null : closing
    // #EXP-2581 (eagent tree.json PARK): its OWN End with pull requests it
    // opened still open parks it instead: nothing ends, CI and the merge wake it.
    const self = args.endedBy?.kind === `session` && args.endedBy.id === session.id
    if (live && self && session.subagentKey === null) {
      const parked = await parkOnOpenPullRequests(tx, session, closingLine && !summaryDropped ? closingLine : null)
      if (parked) return { txid, endedIds: [] as string[], sparedIds: [] as string[], summaryDropped, parked }
    }
    if (live && closingLine && !summaryDropped) await postAgentMessage(tx, session, closingLine)
    // #EXP-2335 (eagent tree.json END): what works below it keeps running
    // (an ended parent is a supported state: `endDeadSessionInTx`), told
    // why and to finish, push and end itself; the rest ends with its line.
    const spared = sparedOnEnd(subtree, session.id)
    const cause: EndCause = {
      top: { id: session.id, title: session.title },
      actor,
      // Never quoted out of a sealed tree: a sealed or dropped summary.
      summary: summaryDropped || sealedReport || isSealedBody(closing) ? null : (closing ?? null),
      summarySealed: summaryDropped || !!sealedReport || isSealedBody(closing),
    }
    const endedIds = await endRowsInTx(
      tx,
      subtree.filter((row) => !spared.has(row.id)),
      { id: session.id, summary: summaryDropped ? null : args.summary, sealedReport },
      args.failure,
      cause
    )
    const sparedIds: string[] = []
    for (const row of subtree) {
      if (!spared.has(row.id) || row.subagentKey !== null || isPersistent(row)) continue
      sparedIds.push(row.id)
      // A WAKING server line: its device delivers it at the turn's edge.
      await insertMessage(tx, row.id, { authorKind: `system`, body: endSparedText(row.busy, cause), consumedAt: null })
    }
    return { txid, endedIds, sparedIds, summaryDropped }
  })
  const reasons = endKillReasons(session.id, result.endedIds)
  const self = args.caller && result.endedIds.includes(args.caller) ? args.caller : null
  await relayKillSessionsBestEffort(result.endedIds.filter((id) => id !== self), reasons)
  if (self) {
    // #EXP-2587 (tree.json END): a session ending itself got "connection
    // closed… the tool may have run" on 27-64% of its end calls: its kill
    // reached the device before the answer. The answer goes first.
    const timer = setTimeout(() => {
      relayKillSessionsBestEffort([self], reasons).catch((e: unknown) => console.error(`[sessions] deferred end kill of ${self}`, e))
    }, SELF_END_KILL_GRACE_MS)
    timer.unref?.()
  }
  // #FEED-388: a park counts as finished for its PR's train: re-run readiness.
  if (result.endedIds.length > 0 || result.parked) trainEdge(session.rootId)
  return result
}

/** #EXP-2587: how long a session that ended itself keeps its run, so the
 *  end call's answer reaches its agent first (its row is ended already). */
export const SELF_END_KILL_GRACE_MS = 5_000

/** #EXP-2335: the person `userId` as an end line names them. */
export async function personActor(userId: string): Promise<EndActor> {
  const [person] = await db.select({ name: users.name, email: users.email }).from(users).where(eq(users.id, userId)).limit(1)
  return { kind: `person`, name: person?.name?.trim() || person?.email || `` }
}

/**
 * Chats (fixtures/chats.json menus): delete a ROOT chat and its whole tree
 * (not an agent's conversation, not an app session). The starter or a team
 * owner. What is live ends first (each row's `session_ended` card, its bus
 * report and the `session.ended` event, like End), then the root goes and
 * the FK cascades take the children, conversations, messages, links and
 * reads; pull requests, events, notifications and drafts keep their rows
 * (SET NULL). Message files fall back to owner-less uploads the orphan
 * sweep reclaims.
 */
export async function deleteSession(args: { userId: string; sessionId: string }): Promise<{ txid: number }> {
  const [session] = await db.select().from(sessions).where(eq(sessions.id, args.sessionId)).limit(1)
  const member = session ? await getTeamMember(args.userId, session.teamId) : undefined
  if (!session || !member) throw new TRPCError({ code: `NOT_FOUND`, message: `Session not found` })
  const owner = member.role === `owner`
  if (!owner && !sessionVisibleTo(session, args.userId)) {
    throw new TRPCError({ code: `NOT_FOUND`, message: `Session not found` })
  }
  if (session.parentId !== null || session.agentId !== null || session.appId !== null) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: `Only a chat's root session can be deleted` })
  }
  if (!owner && session.userId !== args.userId) {
    throw new TRPCError({ code: `FORBIDDEN`, message: `Only the chat's starter or a team owner can delete it` })
  }
  const result = await db.transaction(async (tx) => {
    const txid = await generateTxId(tx)
    // #ERR-5: the whole tree, ancestors first, before its first write.
    await lockTreeRows(tx, session.id)
    await endRowsInTx(tx, await liveSubtree(tx, session), null, `killed`)
    const tree = await tx.select({ id: sessions.id }).from(sessions).where(eq(sessions.rootId, session.id))
    await forgetWatched(tx, tree.map((row) => row.id))
    await closeAskMirrorsOf(tx, tree.map((row) => row.id))
    await tx
      .update(attachments)
      .set({ messageId: null })
      .where(
        inArray(
          attachments.messageId,
          tx.select({ id: messages.id }).from(messages).where(eq(messages.rootId, session.id))
        )
      )
    const kills = await treeKillTargets(tx, [session.id])
    await keysCheckedAtEnd(tx, () => tx.delete(sessions).where(eq(sessions.id, session.id)))
    return { txid, kills }
  })
  await relayKillDeletedBestEffort(result.kills)
  return { txid: result.txid }
}

/** The device reported its process gone: the row ends like an explicit End
 *  of that one session (its live children keep running and report into an
 *  ended parent, pre-consumed). Returns whether THIS call ended it. Only a
 *  CHILD gets here: a chat's root and an agent's conversation survive
 *  their process (`sessions.report` turns their `ended` into `idle`,
 *  FEED-134) and a message resumes the same row. */
export async function endDeadSessionInTx(
  tx: Tx,
  session: TreeRow,
  /** #FEED-253: why its device ended the run (the report says it). */
  endReason?: ReportEndReason
): Promise<boolean> {
  const ended = await endRowsInTx(
    tx,
    [session],
    endReason ? { id: session.id, summary: REPORT_REASONS[endReason] } : null,
    null,
    null,
    // #EXP-2335 (tree.json): no reason = its own line says its process went.
    endReason ? null : endProcessGoneText(),
    // #EXP-2583: a stalled turn its device ended = `watchdog`, else `gone`.
    endReason === `stalled` ? `watchdog` : `gone`
  )
  return ended.length > 0
}

/**
 * EXP-445: the consent behind a hosted run is going away (the host unshares
 * the box, leaves the team, or a team owner drops the share): every live
 * CHAT session someone else started in `teamId` on the machines in
 * `deviceIds` that `hostUserId` HOSTS. Agents never end: `pauseDeviceAgents`
 * disarms them. FEED-148: only the sessions `hostUserId` hosts (the resolved
 * host, `hostedByCondition`), never every session on a machine id they
 * merely registered too. FEED-149: read in the share write's transaction,
 * after `lockDeviceShares` and BEFORE the write, so no other account's share
 * can slip in and change who hosts between the read and the end; hand the
 * ids to `endHostedSessions` after commit.
 */
export async function foreignHostedSessionIds(
  tx: Tx,
  hostUserId: string,
  teamId: string,
  deviceIds: readonly string[]
): Promise<string[]> {
  if (deviceIds.length === 0) return []
  const rows = await tx
    .select({ id: sessions.id })
    .from(sessions)
    .where(
      and(
        ne(sessions.userId, hostUserId),
        eq(sessions.teamId, teamId),
        ne(sessions.status, `ended`),
        isNull(sessions.agentId),
        inArray(sessions.deviceId, [...deviceIds]),
        hostedByCondition(hostUserId, sessions)
      )
    )
  return rows.map((row) => row.id)
}

/** FEED-154: why a share's hosted runs ended, for their end line. */
export type HostedEndReason = {
  /** The account whose action withdrew the share. */
  actorId: string
  /** The machine's label, as its owner named it. */
  deviceLabel: string
  /** `admin`: an instance admin reset the machine's key (FEED-159); the
   *  line names no one, as the admin is no teammate. */
  cause: `unshared` | `removed` | `dropped` | `admin` | `left`
}

/** FEED-154: the end reason a hosted run's Conversation (a server line) and
 *  its parent's report read, instead of a silent end. */
export function hostedEndLine(actor: string, reason: Pick<HostedEndReason, `deviceLabel` | `cause`>): string {
  const machine = reason.deviceLabel
  if (reason.cause === `admin`) return `Ended: An instance admin reset ${machine}'s key, which removed its share with this team.`
  // #EXP-2335: `actor` = the host, who left the team or was removed from it.
  if (reason.cause === `left`) return `Ended: ${actor} is no longer in this team, so the machine this session ran on stopped being shared with it.`
  if (reason.cause === `removed`) return `Ended: ${actor} removed ${machine}, the machine this session ran on.`
  if (reason.cause === `dropped`) return `Ended: ${actor} removed ${machine}'s share with this team.`
  return `Ended: ${actor} stopped sharing ${machine} with this team.`
}

/** FEED-149: end the set `foreignHostedSessionIds` read, after the share
 *  write committed (rows that ended meanwhile stay as they are). FEED-154:
 *  `reason` posts the end line into each ended session and reports it to
 *  its parent. */
export async function endHostedSessions(ids: readonly string[], reason: HostedEndReason): Promise<string[]> {
  if (ids.length === 0) return []
  let line: string
  if (reason.cause === `admin`) line = hostedEndLine(``, reason)
  else {
    const [actor] = await db
      .select({ name: users.name, email: users.email })
      .from(users)
      .where(eq(users.id, reason.actorId))
      .limit(1)
    line = hostedEndLine(actor?.name || actor?.email || `Someone`, reason)
  }
  const endedRows = await db.transaction(async (tx) => {
    const rows = await tx
      .select({
        id: sessions.id,
        parentId: sessions.parentId,
        depth: sessions.depth,
        agentId: sessions.agentId,
        rootId: sessions.rootId,
      })
      .from(sessions)
      .where(and(inArray(sessions.id, [...ids]), ne(sessions.status, `ended`)))
      .orderBy(desc(sessions.depth), asc(sessions.createdAt))
    const ended: string[] = []
    for (const row of rows) {
      if (isPersistent(row)) continue
      await postMovedMessage(tx, row.id, line)
      ended.push(...(await endRowsInTx(tx, [row], { id: row.id, summary: line })))
    }
    return rows.filter((row) => ended.includes(row.id))
  })
  const endedIds = endedRows.map((row) => row.id)
  await relayKillSessionsBestEffort(endedIds, hostedKillReason(reason.cause))
  for (const rootId of new Set(endedRows.map((row) => row.rootId))) trainEdge(rootId)
  return endedIds
}

/**
 * SLOP-2/EXP-1291/NEW-2: a share withdrawn from `teamIds` leaves those
 * teams' agents on this device running on the owner's credentials with
 * nobody able to stop them (agent settings are team-owner-only). Disarm
 * them in the caller's transaction: every trigger of an `agents` row on
 * the device disabled, its conversations idle. Their owners re-arm them on
 * another device.
 */
export async function pauseDeviceAgents(
  tx: Tx,
  teamIds: string[],
  deviceId: string
): Promise<number> {
  if (teamIds.length === 0) return 0
  const paused = await tx
    .update(agents)
    .set({
      triggers: sql`(SELECT coalesce(jsonb_agg(t || '{"enabled": false}'::jsonb), '[]'::jsonb) FROM jsonb_array_elements(${agents.triggers}) t)`,
      updatedAt: new Date(),
    })
    .where(and(agentOnDevice(deviceId), inArray(agents.teamId, teamIds)))
    .returning({ id: agents.id })
  if (paused.length > 0) {
    await tx
      .update(sessions)
      .set({ status: `idle`, busy: false, background: false, updatedAt: new Date() })
      .where(
        and(
          inArray(sessions.agentId, paused.map((row) => row.id)),
          isNull(sessions.parentId),
          ne(sessions.status, `ended`)
        )
      )
  }
  return paused.length
}
