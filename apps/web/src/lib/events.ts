import { and, eq, lt, sql } from "drizzle-orm"
import { eventAbout, issueUpdatedDiff } from "@exp/emcp/events"
import type { EventEmitter } from "@exp/db-schema/domain"
import { contract } from "@exp/domain-contract"
import { db } from "@/db/connection"
import { events, issues, type Event } from "@/db/schema"
import { fireEventTriggersInTx, type EventPrivateDetail } from "@/lib/agents/triggers"
import type { Tx } from "@/lib/sessions/tx"
import { fireWatches, WATCH_COPY } from "@/lib/sessions/watches"
import { currentEventOrigin } from "@/lib/event-origin-scope"

// NEW-2: EVENTS, the team's event stream (synced `events` shape). A row =
// a name + a payload + who emitted it. The server builtins (`issue.created`, `issue.assigned`,
// `issue.status_changed`, `pr.opened`, `pr.merged`, `session.ended`) are
// emitted by the writers that make those moments; anything else comes over
// MCP `events_emit`. Every emit fans out to the agents listening on the
// name (an event trigger) inside the same transaction, as pending input in
// their owners' conversation sessions (#EXP-1829: an app agent's `run`
// triggers run its binding after the commit). #EXP-1409: the payload of an event
// about a session not visible to the whole team names ids only
// (`session.ended`); `pr.*` and `issue.*` carry team-visible rows (the
// `pull_requests` / `issues` shapes sync them to every member anyway), and
// an `events_emit` payload is what its emitter chose to publish.
//
// #EXP-2677 (event log v2, @exp/emcp fixtures/events.json): every row also
// gets `seq` (the resumable order), `subject` + `board_id` (derived from the
// name and payload unless the writer names them), `origin` (the ambient
// `lib/event-origin-scope.ts` unless given) and an optional
// `idempotency_key` (a repeat is a no-op), and NOTIFYs `events_seq` with its
// seq (delivered at commit).

/** The NOTIFY channel a committed event's seq is sent on (P2's dispatcher). */
export const EVENTS_SEQ_CHANNEL = `events_seq`

export interface EmitEventArgs {
  teamId: string
  name: string
  payload?: Record<string, unknown> | null
  /** The emitter: a session (its id), a person, or the server. */
  emittedBy: { sessionId: string } | { userId: string } | { server: true }
  /** #EXP-1409: an event about a PRIVATE session (`origin`): the row (synced
   *  to every member) keeps `payload` (ids only); a trigger firing into a
   *  conversation whose readers may see the origin (`askHidden` false)
   *  carries this payload instead. Never stored. */
  privateDetail?: EventPrivateDetail
  /** #EXP-2677: the resource URI it is about (default: derived, `eventAbout`). */
  subject?: string | null
  /** #EXP-2677: its board (default: the payload's `boardId`). */
  boardId?: string | null
  /** #EXP-2677: `app:<id>` | `upstream:<id>` (default: the ambient origin). */
  origin?: string | null
  /** #EXP-2677: one event per key and team; a repeat emits nothing. */
  idempotencyKey?: string
}

/** Emits one event: the row, its NOTIFY, the agent triggers and session
 *  watches listening on it. A repeated `idempotencyKey` returns the first
 *  row and fires nothing. */
export async function emitEventInTx(tx: Tx, args: EmitEventArgs): Promise<Event> {
  const by: EventEmitter =
    `sessionId` in args.emittedBy ? `session` : `userId` in args.emittedBy ? `user` : `server`
  const payload = args.payload ?? {}
  const about = eventAbout(args.name, payload)
  const [row] = await tx
    .insert(events)
    .values({
      teamId: args.teamId,
      name: args.name,
      payload,
      emittedBy: by,
      sessionId: `sessionId` in args.emittedBy ? args.emittedBy.sessionId : null,
      userId: `userId` in args.emittedBy ? args.emittedBy.userId : null,
      subject: args.subject !== undefined ? args.subject : about.subject,
      boardId: args.boardId !== undefined ? args.boardId : about.boardId,
      origin: args.origin !== undefined ? args.origin : currentEventOrigin(),
      idempotencyKey: args.idempotencyKey ?? null,
    })
    .onConflictDoNothing({
      target: [events.teamId, events.idempotencyKey],
      where: sql`idempotency_key IS NOT NULL`,
    })
    .returning()
  if (!row) {
    const [first] = await tx
      .select()
      .from(events)
      .where(and(eq(events.teamId, args.teamId), eq(events.idempotencyKey, args.idempotencyKey!)))
      .limit(1)
    return first!
  }
  await tx.execute(sql`SELECT pg_notify(${EVENTS_SEQ_CHANNEL}, ${String(row.seq)})`)
  await fireEventTriggersInTx(tx, row, args.privateDetail)
  await fireWatchesOnEvent(tx, row)
  // #VAPP-347: the apps listening on the log (their `on` handlers and record
  // triggers) run once the row is committed; what a run wrote runs nothing.
  if (!row.origin?.startsWith(`run:`)) {
    void import(`@/lib/apps/app-events`)
      .then((m) => m.onEventCommitted(row))
      .catch((err) => console.error(`[app-events] dispatch failed:`, err))
  }
  return row
}

const text = (value: unknown): string | null => (typeof value === `string` && value.trim() ? value : null)

/** #NEW-49 (eagent wakeups.json WATCH EVENTS): the builtin events that fire
 *  session watches: a merge fires every watch on the PR, an issue's move its
 *  `issue_status` watches, a trashed or purged issue every watch on it. */
async function fireWatchesOnEvent(tx: Tx, row: Event): Promise<void> {
  const payload = (row.payload ?? {}) as Record<string, unknown>
  if (row.name === `pr.merged` && text(payload.pullRequestId)) {
    await fireWatches(tx, {
      kind: `pr_closed`,
      subjectId: payload.pullRequestId as string,
      text: WATCH_COPY.prMerged(Number(payload.number)),
    })
    return
  }
  const issueId = text(payload.issueId)
  if (!issueId) return
  const identifier = text(payload.identifier) ?? `The issue`
  if (row.name === `issue.status_changed`) {
    const status = text(payload.status)
    const name = text(payload.toName) ?? status ?? `a new status`
    await fireWatches(tx, {
      kind: `issue_status`,
      subjectId: issueId,
      status: [status, text(payload.toName)].filter((value): value is string => value !== null),
      text: WATCH_COPY.issueMoved(identifier, name),
    })
  } else if (row.name === `issue.deleted` || row.name === `issue.purged`) {
    await fireWatches(tx, { kind: `gone`, subjectId: issueId, text: WATCH_COPY.issueGone(identifier) })
  }
}

/** Rows older than `events.retentionDays` go (the watchdog's sweep). */
export async function pruneEvents(now: Date = new Date()): Promise<number> {
  const cutoff = new Date(now.getTime() - contract.events.retentionDays * 24 * 60 * 60 * 1000)
  const gone = await db.delete(events).where(lt(events.createdAt, cutoff)).returning({ id: events.id })
  return gone.length
}

/** The builtin `issue.created` / `issue.status_changed` / `issue.assigned` events: the issue's
 *  identity rides the payload (plus the writer's extras). A vanished issue
 *  emits nothing. */
export async function emitIssueEventInTx(
  tx: Tx,
  args: {
    issueId: string
    teamId: string
    name: `issue.created` | `issue.status_changed` | `issue.assigned` | `issue.updated` | `label.added` | `label.removed`
    payload: Record<string, unknown>
    emittedBy: EmitEventArgs[`emittedBy`]
  }
): Promise<Event | null> {
  const [issue] = await tx
    .select({
      identifier: issues.identifier,
      title: issues.title,
      boardId: issues.boardId,
      status: issues.status,
      statusId: issues.statusId,
    })
    .from(issues)
    .where(eq(issues.id, args.issueId))
    .limit(1)
  if (!issue) return null
  return emitEventInTx(tx, {
    teamId: args.teamId,
    name: args.name,
    payload: { issueId: args.issueId, ...issue, ...args.payload },
    emittedBy: args.emittedBy,
  })
}

/** #EXP-2677: the ONE `issue.updated` of a write (fixtures/events.json):
 *  the changed tracked fields between `before` and `after`; nothing changed
 *  = no event. */
export async function emitIssueUpdatedInTx(
  tx: Tx,
  args: {
    issueId: string
    teamId: string
    before: Record<string, unknown>
    after: Record<string, unknown>
    emittedBy: EmitEventArgs[`emittedBy`]
  }
): Promise<Event | null> {
  const diff = issueUpdatedDiff(args.before, args.after)
  if (!diff) return null
  return emitIssueEventInTx(tx, {
    issueId: args.issueId,
    teamId: args.teamId,
    name: `issue.updated`,
    payload: { fields: diff.fields, changes: diff.changes },
    emittedBy: args.emittedBy,
  })
}

/** #EXP-2677: `comment.created|updated|deleted` (ids only, never the body). */
export async function emitCommentEventInTx(
  tx: Tx,
  args: {
    name: `comment.created` | `comment.updated` | `comment.deleted`
    teamId: string
    comment: { id: string; issueId: string; boardId: string | null; parentId: string | null; authorId: string | null; audience: string | null }
    emittedBy: EmitEventArgs[`emittedBy`]
  }
): Promise<Event | null> {
  const [issue] = await tx
    .select({ identifier: issues.identifier, boardId: issues.boardId })
    .from(issues)
    .where(eq(issues.id, args.comment.issueId))
    .limit(1)
  return emitEventInTx(tx, {
    teamId: args.teamId,
    name: args.name,
    payload: {
      commentId: args.comment.id,
      issueId: args.comment.issueId,
      identifier: issue?.identifier ?? null,
      boardId: issue?.boardId ?? args.comment.boardId,
      parentId: args.comment.parentId,
      authorId: args.comment.authorId,
      audience: args.comment.audience,
    },
    emittedBy: args.emittedBy,
  })
}
