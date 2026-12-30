// #EXP-2678 (event core P2, @exp/emcp fixtures/events.json `mcp`): the MCP
// Events extension, SEP-3415 `io.modelcontextprotocol/events`
// (github.com/modelcontextprotocol/ext-events, specification/beta/events),
// on the stateless POST-only /api/mcp of MCP 2026-07-28:
// - `events/list` (§Listing Available Events) and `events/poll`
//   (§Poll-Based Delivery) are ordinary requests on the SDK server;
// - `events/stream` (§Push-Based Delivery) is a POST answered as SSE,
//   served here beside the SDK (gate.ts hands it over): `active`, then one
//   `event` per row, `heartbeat` whenever heartbeatMs passes silent,
//   `terminated` when the caller loses a team or the node stops. The rows
//   come from the node's one dispatcher (lib/events-dispatcher.ts).
// Only the 2026-07-28 era and only external callers (a launched session
// reads exponential_events) get it, like extensions.ts declares it.
import { ProtocolError, type McpServer } from "@modelcontextprotocol/server"
import { z } from "zod"
import {
  encodeEventCursor,
  EVENTS_ERRORS,
  EVENTS_LIMITS,
  eventOccurrence,
  parseEventFilter,
  SUBSCRIPTION_ID_META,
  type EventFilter,
} from "@exp/emcp/events"
import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { mcpSignIns } from "@/db/schema"
import { hasEndedSince } from "@/lib/auth/access-ends"
import { signInStands } from "@/lib/auth/signed-in-with"
import { getUserTeamIds } from "@/lib/auth/membership"
import { eventDispatcher, type EventDispatcher } from "@/lib/events-dispatcher"
import {
  assertEventNames,
  eventDescriptors,
  EventFeedError,
  filterTeams,
  pollEvents,
  resolveStart,
  eventHorizon,
  eventReach,
  readableTeamIds,
} from "@/lib/events-feed"
import { subscribeWebhook, unsubscribeWebhook } from "@/lib/events-webhooks"
import type { EmcpContext, Principal } from "./request-context"
import type { McpAccess } from "./scope"

const looseParams = z.looseObject({})
const METHOD_NOT_FOUND = -32601

/** A feed refusal as SEP-3415's JSON-RPC error. */
export function eventsProtocolError(error: unknown): ProtocolError {
  if (error instanceof ProtocolError) return error
  if (error instanceof EventFeedError) {
    const codes: Record<EventFeedError[`kind`], number> = {
      invalidParams: EVENTS_ERRORS.invalidParams,
      notFound: EVENTS_ERRORS.notFound,
      forbidden: EVENTS_ERRORS.forbidden,
      callbackEndpointError: EVENTS_ERRORS.callbackEndpointError,
      resourceExhausted: EVENTS_ERRORS.resourceExhausted,
    }
    return new ProtocolError(codes[error.kind], error.message, error.data)
  }
  throw error
}

const invalid = (message: string) => new ProtocolError(EVENTS_ERRORS.invalidParams, message)

export interface ParsedSubscription {
  name: string
  filter: EventFilter
  cursor: string | null
  maxAgeMs?: number
  maxEvents?: number
  heartbeatMs?: number
}

/** The params every events/* request shares (name, arguments, cursor, maxAgeMs). */
export function parseSubscriptionParams(params: Record<string, unknown>): ParsedSubscription {
  const name = params.name
  if (typeof name !== `string` || !name || name.length > 128) throw invalid(`name must be an event name`)
  const filter = parseEventFilter(params.arguments)
  if (typeof filter === `string`) throw invalid(filter)
  const cursor = params.cursor
  if (cursor !== undefined && cursor !== null && typeof cursor !== `string`) throw invalid(`cursor must be a string or null`)
  const num = (key: string): number | undefined => {
    const value = params[key]
    if (value === undefined || value === null) return undefined
    if (typeof value !== `number` || !Number.isFinite(value) || value < 0) throw invalid(`${key} must be a non-negative number`)
    return value
  }
  return {
    name,
    filter,
    cursor: (cursor as string | null | undefined) ?? null,
    maxAgeMs: num(`maxAgeMs`),
    maxEvents: num(`maxEvents`),
    heartbeatMs: num(`heartbeatMs`),
  }
}

/** Who subscribes: the member, through one OAuth sign-in or their own credential. */
const subscriberOf = ({ userId, oauth }: Principal) => ({ userId, clientId: oauth?.clientId ?? null, signInId: oauth?.signInId ?? null })

/** events/list + events/poll on the SDK server (external callers, 2026-07-28);
 *  #EXP-2679: + events/subscribe and events/unsubscribe (§Webhook-Based
 *  Delivery, lib/events-webhooks.ts; the principal = the member). */
export function registerEvents(server: McpServer, access: McpAccess, ctx: EmcpContext): void {
  const modernOnly = () => {
    if (ctx.client.era !== `modern`) throw new ProtocolError(METHOD_NOT_FOUND, `Method not found`)
  }
  server.server.setRequestHandler(`events/list`, { params: looseParams }, async () => {
    modernOnly()
    return { resultType: `complete`, events: await eventDescriptors(await readableTeamIds(ctx.principal.userId, access)) }
  })
  server.server.setRequestHandler(`events/poll`, { params: looseParams }, async (params: Record<string, unknown>) => {
    modernOnly()
    const sub = parseSubscriptionParams(params)
    try {
      const result = await pollEvents({
        names: [sub.name],
        filter: sub.filter,
        visibleTeamIds: await readableTeamIds(ctx.principal.userId, access, sub.filter),
        cursor: sub.cursor,
        maxEvents: sub.maxEvents,
        maxAgeMs: sub.maxAgeMs,
      })
      return {
        resultType: `complete`,
        events: result.events.map(({ eventId, name, timestamp, data }) => ({ eventId, name, timestamp, data })),
        cursor: result.cursor,
        truncated: result.truncated,
        hasMore: result.hasMore,
        nextPollMs: EVENTS_LIMITS.nextPollMs,
      }
    } catch (error) {
      throw eventsProtocolError(error)
    }
  })
  server.server.setRequestHandler(`events/subscribe`, { params: looseParams }, async (params: Record<string, unknown>) => {
    modernOnly()
    try {
      const caller = { ...subscriberOf(ctx.principal), access, since: ctx.principal.since, credentialId: ctx.principal.credentialId ?? null }
      return { ...(await subscribeWebhook(caller, params)) }
    } catch (error) {
      throw eventsProtocolError(error)
    }
  })
  server.server.setRequestHandler(`events/unsubscribe`, { params: looseParams }, async (params: Record<string, unknown>) => {
    modernOnly()
    try {
      return { resultType: `complete`, ...(await unsubscribeWebhook(subscriberOf(ctx.principal), params)) }
    } catch (error) {
      throw eventsProtocolError(error)
    }
  })
}

// ── events/stream ────────────────────────────────────────────────────

const openStreams = new Map<string, number>()

export interface StreamCaller {
  userId: string
  access: McpAccess
  /** When its request came (unix ms), and what it stands on: an OAuth
   *  sign-in, or the member's own session or key. */
  since?: number
  signInId?: string | null
  credentialId?: string | null
}

/** The credential that opened a stream is gone: everything of the member's
 *  ended, or this key or connection. */
async function streamEnded(caller: StreamCaller): Promise<boolean> {
  if (caller.since !== undefined && (await hasEndedSince(db, caller.userId, caller.since))) return true
  if (caller.signInId) {
    return (await db.select({ id: mcpSignIns.id }).from(mcpSignIns).where(eq(mcpSignIns.id, caller.signInId)).limit(1)).length === 0
  }
  return caller.credentialId ? !(await signInStands(db, caller.credentialId)) : false
}

const rpcError = (id: unknown, code: number, message: string, data?: unknown) =>
  new Response(JSON.stringify({ jsonrpc: `2.0`, id, error: { code, message, ...(data !== undefined ? { data } : {}) } }), {
    status: 200,
    headers: { "content-type": `application/json` },
  })

/** SEP-3415 §Push-Based Delivery: one `events/stream` POST answered as SSE.
 *  An invalid subscription answers a JSON-RPC error and opens no stream. */
export async function serveEventsStream(
  caller: StreamCaller,
  message: { id?: unknown; params?: unknown },
  opts: { dispatcher?: EventDispatcher; now?: () => Date; signal?: AbortSignal } = {}
): Promise<Response> {
  const id = message.id ?? null
  const dispatcher = opts.dispatcher ?? eventDispatcher
  const now = opts.now ?? (() => new Date())
  let sub: ParsedSubscription
  let teamIds: string[]
  let start: Awaited<ReturnType<typeof resolveStart>>
  try {
    sub = parseSubscriptionParams((message.params ?? {}) as Record<string, unknown>)
    teamIds = filterTeams(sub.filter, await readableTeamIds(caller.userId, caller.access, sub.filter))
    await assertEventNames([sub.name], teamIds)
    start = await resolveStart(sub.cursor, sub.maxAgeMs, now())
  } catch (error) {
    const e = error instanceof ProtocolError || error instanceof EventFeedError ? eventsProtocolError(error) : null
    if (!e) throw error
    return rpcError(id, e.code, e.message, e.data)
  }
  const count = openStreams.get(caller.userId) ?? 0
  if (count >= EVENTS_LIMITS.streamsPerPrincipal) {
    return rpcError(id, EVENTS_ERRORS.resourceExhausted, `Too many event streams`, { limit: `streams`, max: EVENTS_LIMITS.streamsPerPrincipal })
  }
  openStreams.set(caller.userId, count + 1)

  const heartbeatMs = Math.min(
    Math.max(Math.floor(sub.heartbeatMs ?? EVENTS_LIMITS.heartbeatMsDefault), EVENTS_LIMITS.heartbeatMsMin),
    EVENTS_LIMITS.heartbeatMsMax
  )
  const meta = { [SUBSCRIPTION_ID_META]: id }
  const encoder = new TextEncoder()
  let closed = false
  let unsubscribe: (() => void) | null = null
  let timer: ReturnType<typeof setInterval> | null = null
  let lastSent = Date.now()
  let cursor = ``

  const stream = new ReadableStream<Uint8Array>({
    start: async (controller) => {
      const send = (method: string, params: Record<string, unknown>) => {
        if (closed) return
        lastSent = Date.now()
        controller.enqueue(encoder.encode(`event: message\ndata: ${JSON.stringify({ jsonrpc: `2.0`, method, params: { ...params, _meta: meta } })}\n\n`))
      }
      const close = (terminated?: { code: number; message: string; data?: unknown }) => {
        if (closed) return
        if (terminated) send(`notifications/events/terminated`, { error: terminated })
        closed = true
        unsubscribe?.()
        if (timer) clearInterval(timer)
        openStreams.set(caller.userId, Math.max(0, (openStreams.get(caller.userId) ?? 1) - 1))
        try {
          controller.close()
        } catch {
          // already closed by the client
        }
      }
      opts.signal?.addEventListener(`abort`, () => close())

      // A cursor at the start: the caller's, else the horizon / maxAge window.
      const from = start.start ?? { txId: `0`, seq: 0 }
      const since = start.since
      cursor = encodeEventCursor(start.start ?? (await eventHorizon()), now().getTime())
      send(`notifications/events/active`, { cursor, truncated: start.truncated, heartbeatMs })
      unsubscribe = await dispatcher.subscribe({
        teamIds,
        names: [sub.name],
        filter: sub.filter,
        cursor: from,
        deliver: (row, position) => {
          if (since && row.createdAt < since) return
          cursor = encodeEventCursor(position, now().getTime())
          send(`notifications/events/event`, { ...eventOccurrence(row), cursor })
        },
        advanced: (position) => {
          cursor = encodeEventCursor(position, now().getTime())
        },
      })
      timer = setInterval(() => {
        void (async () => {
          // Access is rechecked at each beat: an ended credential or a lost team ends the stream.
          if (await streamEnded(caller).catch(() => false)) {
            close({ code: EVENTS_ERRORS.forbidden, message: `Access was revoked` })
            return
          }
          const ids = await getUserTeamIds(caller.userId).catch(() => null)
          const teams = ids ? new Set(eventReach(ids, caller.access, sub.filter)) : null
          if (teams && teamIds.some((teamId) => !teams.has(teamId))) {
            close({ code: EVENTS_ERRORS.forbidden, message: `Access to a subscribed team was revoked` })
            return
          }
          if (Date.now() - lastSent >= heartbeatMs - 50) send(`notifications/events/heartbeat`, { cursor })
        })()
      }, Math.max(1000, Math.floor(heartbeatMs / 2)))
      ;(timer as { unref?: () => void }).unref?.()
    },
    cancel: () => {
      if (closed) return
      closed = true
      unsubscribe?.()
      if (timer) clearInterval(timer)
      openStreams.set(caller.userId, Math.max(0, (openStreams.get(caller.userId) ?? 1) - 1))
    },
  })
  return new Response(stream, {
    status: 200,
    headers: { "content-type": `text/event-stream`, "cache-control": `no-cache, no-transform`, "x-accel-buffering": `no` },
  })
}
