// #EXP-2678 (event core P2, @exp/emcp fixtures/events.json `mcp`): THE read
// side of the event log. Every reader goes through it: MCP `events/list`,
// `events/poll` and `events/stream` (lib/emcp/events-mcp.ts), the app-only
// `events_poll` of MCP Apps hosts and the apps' `on:` handlers (#VAPP-347).
// Rows are returned in (tx_id, seq) order and only below the visibility
// horizon `pg_snapshot_xmin(pg_current_snapshot())`: a transaction still
// running can hold a lower seq than one already committed, and a cursor
// must never step over its row (events.json `tx_id`).
import { and, eq, gte, inArray, or, sql, type SQL } from "drizzle-orm"
import { contract } from "@exp/domain-contract"
import { AGENT_SETTINGS_COPY } from "@exp/domain-contract/agent-settings"
import {
  cursorTruncated,
  decodeEventCursor,
  encodeEventCursor,
  EVENT_INPUT_SCHEMA,
  EVENTS_LIMITS,
  eventNameKnown,
  eventOccurrence,
  eventPayloadSchema,
  type EventFilter,
  type EventPosition,
} from "@exp/emcp/events"
import { db } from "@/db/connection"
import { getUserTeamIds } from "@/lib/auth/membership"
import type { McpAccess } from "@/lib/emcp/scope"
import { events, type Event } from "@/db/schema"

// #EXP-2679: + webhook subscribe's CallbackEndpointError and ResourceExhausted.
export type FeedErrorKind = `invalidParams` | `notFound` | `forbidden` | `callbackEndpointError` | `resourceExhausted`

/** A reader's refusal; the MCP layer maps `kind` to SEP-3415's codes. */
export class EventFeedError extends Error {
  constructor(
    readonly kind: FeedErrorKind,
    message: string,
    readonly data?: Record<string, unknown>
  ) {
    super(message)
  }
}

/** The builtin and observability names (contract `events`). */
export const SERVER_EVENT_NAMES: readonly string[] = [...contract.events.builtinNames, ...contract.events.observabilityNames]

/** Extra declared names per team (#VAPP-347: an app's package `events`). */
export type DescriptorSource = (teamIds: readonly string[]) => Promise<EventDescriptor[]>
const sources: DescriptorSource[] = []

/** Registers a source of declared event types (an app's package events). */
export function registerEventDescriptorSource(source: DescriptorSource): void {
  sources.push(source)
}

export interface EventDescriptor {
  name: string
  description: string
  delivery: Array<`poll` | `push` | `webhook`>
  inputSchema: Record<string, unknown>
  payloadSchema: Record<string, unknown>
}

/** Whether webhook delivery is offered (#EXP-2679 turns it on). */
let webhookDelivery = false
export function enableWebhookDelivery(): void {
  webhookDelivery = true
}
const delivery = (): EventDescriptor[`delivery`] => (webhookDelivery ? [`poll`, `push`, `webhook`] : [`poll`, `push`])

const builtinDescription = (name: string) =>
  (AGENT_SETTINGS_COPY.events as Record<string, string>)[name] ??
  (name === `trigger.fired` ? `When the server posts an agent trigger's firing` : name === `trigger.failed` ? `When a due trigger firing fails` : name)

/** SEP-3415 §Listing Available Events: every type the caller may subscribe to. */
export async function eventDescriptors(teamIds: readonly string[], now: Date = new Date()): Promise<EventDescriptor[]> {
  const out = new Map<string, EventDescriptor>()
  for (const name of SERVER_EVENT_NAMES) {
    out.set(name, {
      name,
      description: builtinDescription(name),
      delivery: delivery(),
      inputSchema: EVENT_INPUT_SCHEMA,
      payloadSchema: eventPayloadSchema(name),
    })
  }
  for (const source of sources) {
    for (const declared of await source(teamIds)) out.set(declared.name, { ...declared, delivery: delivery() })
  }
  for (const name of await seenNames(teamIds, now)) {
    if (out.has(name)) continue
    out.set(name, {
      name,
      description: `A custom event (events_emit)`,
      delivery: delivery(),
      inputSchema: EVENT_INPUT_SCHEMA,
      payloadSchema: eventPayloadSchema(name),
    })
  }
  return [...out.values()].sort((a, b) => a.name.localeCompare(b.name))
}

const retentionCutoff = (now: Date) => new Date(now.getTime() - contract.events.retentionDays * 24 * 60 * 60 * 1000)

async function seenNames(teamIds: readonly string[], now: Date): Promise<string[]> {
  if (teamIds.length === 0) return []
  const rows = await db
    .selectDistinct({ name: events.name })
    .from(events)
    .where(and(inArray(events.teamId, [...teamIds]), gte(events.createdAt, retentionCutoff(now))))
    .limit(500)
  return rows.map((row) => row.name)
}

/** Every name in `names` is one the caller may read (else NotFound). */
export async function assertEventNames(names: readonly string[], teamIds: readonly string[]): Promise<void> {
  const unknown = names.filter((name) => !SERVER_EVENT_NAMES.includes(name))
  if (unknown.length === 0) return
  const known = new Set((await eventDescriptors(teamIds)).map((d) => d.name))
  for (const name of unknown) {
    if (!eventNameKnown(name, SERVER_EVENT_NAMES, known)) {
      throw new EventFeedError(`notFound`, `Unknown event ${name}`, { kind: `event`, name })
    }
  }
}

/** The teams a principal's events come from (SEP-3415 §Authorization: a
 *  subscriber reads only what its credential reads). Full access (cookie,
 *  unscoped key) = every membership; a scoped credential = its whole-team
 *  grants, plus the host team of an individually granted board when the
 *  filter pins that board (`subscriptionWhere` then reads only its rows). */
export function eventReach(memberTeamIds: readonly string[], access: McpAccess, filter: EventFilter = {}): string[] {
  if (access.full) return [...memberTeamIds]
  const board = filter.boardId && access.grantedBoardIds.has(filter.boardId)
  return memberTeamIds.filter((id) => access.fullTeamIds.has(id) || (board && access.visibleTeamIds.has(id)))
}

/** `eventReach` over the member's current teams. */
export async function readableTeamIds(userId: string, access: McpAccess, filter: EventFilter = {}): Promise<string[]> {
  return eventReach(await getUserTeamIds(userId), access, filter)
}

/** The teams a filter reads: its `teamId` (which must be visible) or every visible one. */
export function filterTeams(filter: EventFilter, visibleTeamIds: readonly string[]): string[] {
  if (!filter.teamId) return [...visibleTeamIds]
  if (!visibleTeamIds.includes(filter.teamId)) throw new EventFeedError(`forbidden`, `Not a team you can read`, { teamId: filter.teamId })
  return [filter.teamId]
}

/** The visibility horizon: every transaction below it has finished. */
export async function eventHorizon(): Promise<EventPosition> {
  const result = await db.execute(sql`SELECT pg_snapshot_xmin(pg_current_snapshot())::text AS xmin`)
  const xmin = (result.rows[0] as { xmin: string }).xmin
  return { txId: xmin, seq: 0 }
}

// The horizon is read FIRST and the rows below THAT value: a transaction
// that commits between the two reads is either below it (finished before
// it was taken, so visible to the row read) or at/above it (left for the
// next read). Never the snapshot's own xmin, which may move past rows the
// read did not see.
const below = (horizon: EventPosition) => sql`${events.txId} < ${horizon.txId}::xid8`
const after = (p: EventPosition) => sql`(${events.txId}, ${events.seq}) > (${p.txId}::xid8, ${p.seq})`
const positionOf = (row: Pick<Event, `txId` | `seq`>): EventPosition => ({ txId: String(row.txId), seq: Number(row.seq) })

/** The WHERE of a subscription (names + filter over the given teams). */
export function subscriptionWhere(names: readonly string[], filter: EventFilter, teamIds: readonly string[]): SQL {
  const clauses: SQL[] = [inArray(events.teamId, [...teamIds]), inArray(events.name, [...names])]
  if (filter.boardId) clauses.push(eq(events.boardId, filter.boardId))
  if (filter.issueId) clauses.push(sql`${events.payload}->>'issueId' = ${filter.issueId}`)
  if (filter.sessionId) {
    clauses.push(or(eq(events.subject, `exp://sessions/${filter.sessionId}`), eq(events.sessionId, filter.sessionId))!)
  }
  return and(...clauses)!
}

export interface PollArgs {
  names: readonly string[]
  filter: EventFilter
  /** The teams the caller may read (its credential's visible teams). */
  visibleTeamIds: readonly string[]
  cursor: string | null
  maxEvents?: number
  maxAgeMs?: number
  now?: Date
}

export interface PolledEvent {
  eventId: string
  name: string
  timestamp: string
  data: Record<string, unknown>
  cursor: string
  /** The row as read (the dispatcher and the apps' handlers use it). */
  row: Event
}

export interface PollResult {
  events: PolledEvent[]
  cursor: string
  truncated: boolean
  hasMore: boolean
}

/** Where a cursor resumes: its position, or (null) the horizon / the maxAge window. */
export async function resolveStart(
  cursor: string | null,
  maxAgeMs: number | undefined,
  now: Date,
  horizon?: EventPosition
): Promise<{ start: EventPosition | null; since: Date | null; truncated: boolean }> {
  if (cursor === null) {
    if (maxAgeMs !== undefined && maxAgeMs > 0) {
      const since = new Date(Math.max(now.getTime() - maxAgeMs, retentionCutoff(now).getTime()))
      return { start: null, since, truncated: false }
    }
    return { start: horizon ?? (await eventHorizon()), since: null, truncated: false }
  }
  const decoded = decodeEventCursor(cursor)
  if (!decoded) throw new EventFeedError(`invalidParams`, `Malformed cursor`)
  if (cursorTruncated(decoded.issuedAtMs, now.getTime(), contract.events.retentionDays)) {
    return { start: null, since: retentionCutoff(now), truncated: true }
  }
  return { start: decoded.position, since: null, truncated: false }
}

/** SEP-3415 §Poll-Based Delivery: the rows after `cursor` matching the subscription. */
export async function pollEvents(args: PollArgs): Promise<PollResult> {
  const now = args.now ?? new Date()
  const teamIds = filterTeams(args.filter, args.visibleTeamIds)
  await assertEventNames(args.names, teamIds)
  const max = Math.min(Math.max(1, Math.floor(args.maxEvents ?? EVENTS_LIMITS.maxEventsDefault)), EVENTS_LIMITS.maxEventsMax)
  const horizon = await eventHorizon()
  const { start, since, truncated } = await resolveStart(args.cursor, args.maxAgeMs, now, horizon)
  if (teamIds.length === 0) return { events: [], cursor: encodeEventCursor(horizon, now.getTime()), truncated, hasMore: false }
  const rows = await db
    .select()
    .from(events)
    .where(
      and(
        subscriptionWhere(args.names, args.filter, teamIds),
        below(horizon),
        start ? after(start) : undefined,
        since ? gte(events.createdAt, since) : undefined
      )
    )
    .orderBy(events.txId, events.seq)
    .limit(max + 1)
  const hasMore = rows.length > max
  const page = rows.slice(0, max)
  const polled = page.map((row) => ({
    ...eventOccurrence(row),
    cursor: encodeEventCursor(positionOf(row), now.getTime()),
    row,
  }))
  // The cursor passes the rows the filter skipped: up to the horizon when
  // nothing more waits, else the last row returned.
  const last = page.length ? positionOf(page[page.length - 1]!) : null
  const next = hasMore ? last! : laterOf(last, horizon, start)
  return { events: polled, cursor: encodeEventCursor(next, now.getTime()), truncated, hasMore }
}

function laterOf(last: EventPosition | null, horizon: EventPosition, start: EventPosition | null): EventPosition {
  let best = horizon
  for (const p of [last, start]) {
    if (!p) continue
    const a = BigInt(p.txId)
    const b = BigInt(best.txId)
    if (a > b || (a === b && p.seq > best.seq)) best = p
  }
  return best
}

/** The rows of every team in `teamIds` after `from`, below `horizon` (read
 *  first, `eventHorizon`): the dispatcher's one batched read per wake-up. */
export async function readEventsAfter(
  from: EventPosition,
  teamIds: readonly string[],
  horizon: EventPosition,
  limit = 500
): Promise<Event[]> {
  if (teamIds.length === 0) return []
  return db
    .select()
    .from(events)
    .where(and(inArray(events.teamId, [...teamIds]), below(horizon), after(from)))
    .orderBy(events.txId, events.seq)
    .limit(limit)
}

export { positionOf as eventPosition }

/** The subscription's rows in (from, to]: a new stream's catch-up to the
 *  dispatcher's position (every transaction below it has finished). */
export async function readSubscriptionBetween(
  names: readonly string[],
  filter: EventFilter,
  teamIds: readonly string[],
  from: EventPosition,
  to: EventPosition,
  limit = 500
): Promise<Event[]> {
  if (teamIds.length === 0) return []
  return db
    .select()
    .from(events)
    .where(
      and(
        subscriptionWhere(names, filter, teamIds),
        after(from),
        sql`(${events.txId}, ${events.seq}) <= (${to.txId}::xid8, ${to.seq})`
      )
    )
    .orderBy(events.txId, events.seq)
    .limit(limit)
}
