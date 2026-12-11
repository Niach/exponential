// #EXP-2680 (event core P5, @exp/emcp upstream.json `events`: its
// `$comment` is the spec): the server's CONSUMER of upstream MCP events
// (SEP-3415). A team owner subscribes a team MCP server's event for the team
// or for an app binding (`mcp_event_subscriptions`); each occurrence, by
// webhook (`POST /api/mcp-events/<id>`, Standard Webhooks), by `events/poll`
// (the watchdog) or forwarded by the member's device hub (`events/stream` on
// a stdio/LAN server), is re-emitted ONCE into the team event log as
// `upstream.<server>.<name>` (origin `upstream:<serverId>`, idempotency key
// `upstream:<serverId>:<eventId>`).
import { and, eq, isNotNull, lte, or, sql } from "drizzle-orm"
import { argsHash } from "@exp/emcp/audit"
import { upstreamRoute } from "@exp/emcp/upstream"
import {
  eventDelivery,
  newUpstreamWebhookSecret,
  pollDelayMs,
  refreshDue,
  UPSTREAM_EVENTS,
  upstreamOccurrence,
  upstreamWebhookPath,
  verifyStandardWebhook,
  webhookBody,
  webhookHttpStatus,
  type EventDelivery,
  type UpstreamOccurrence,
  type WebhookRefusal,
} from "@exp/emcp/upstream-events"
import type { StreamForward } from "@exp/emcp/hub"
import { db as defaultDb } from "@/db/connection"
import { apps, devices, events, mcpEventSubscriptions, mcpServers, type McpEventSubscription } from "@/db/schema"
import { emitEventInTx } from "@/lib/events"
import { headReader, publishedReader, readerUpstreams } from "@/lib/apps/app-reader"
import { resolveForLaunch, type ResolvedMcpServer } from "@/lib/emcp/upstream/credentials"
import { loadRoutedServer } from "@/lib/emcp/upstream/device-call"
import { eventsRequest, upstreamError, withUpstream } from "@/lib/emcp/upstream/mcp-client"
import { eventSubscriptionSlot, openSecret, sealSecret } from "@/lib/emcp/vault"
import { appBaseUrl } from "@/lib/notification-email-policy"

type Db = typeof defaultDb

/** Where the upstream POSTs a webhook subscription's deliveries. */
export function upstreamWebhookUrl(subscriptionId: string): string {
  return `${appBaseUrl()}${upstreamWebhookPath(subscriptionId)}`
}

const ingressHttps = () => appBaseUrl().startsWith(`https://`)

/** A subscription as the MCP tools show it (never the secret). */
export interface EventSubscriptionView {
  id: string
  serverId: string
  appId: string | null
  name: string
  arguments: Record<string, unknown>
  delivery: string
  status: string
  error: string | null
  createdAt: string
}

export function subscriptionView(row: McpEventSubscription): EventSubscriptionView {
  return {
    id: row.id,
    serverId: row.serverId,
    appId: row.appId,
    name: row.name,
    arguments: row.arguments,
    delivery: row.delivery,
    status: row.status,
    error: row.error,
    createdAt: row.createdAt.toISOString(),
  }
}

export class EventSubscriptionError extends Error {}

interface ServerRow {
  id: string
  teamId: string
  name: string
  transport: string
  deviceId: string | null
  deviceOwnerId: string | null
}

async function loadServer(db: Db, teamId: string, serverId: string): Promise<ServerRow> {
  const [row] = await db
    .select({ id: mcpServers.id, teamId: mcpServers.teamId, name: mcpServers.name, transport: mcpServers.transport, deviceId: mcpServers.deviceId, deviceOwnerId: devices.userId })
    .from(mcpServers)
    .leftJoin(devices, eq(devices.id, mcpServers.deviceId))
    .where(and(eq(mcpServers.id, serverId), eq(mcpServers.teamId, teamId)))
    .limit(1)
  if (!row) throw new EventSubscriptionError(`MCP server not found`)
  return row
}

function routeOf(server: ServerRow, userId: string): `server` | `device` {
  const route = upstreamRoute(
    { name: server.name, transport: server.transport as `http` | `stdio`, device: server.deviceId && server.deviceOwnerId ? { id: server.deviceId, ownerId: server.deviceOwnerId, label: `` } : null },
    userId
  )
  if (`error` in route) throw new EventSubscriptionError(route.message)
  return route.route
}

/** The member's http entry for a server the instance reaches. */
async function entryOf(db: Db, server: ServerRow, userId: string): Promise<{ url: string; headers: Record<string, string> }> {
  const launch = await resolveForLaunch(db, { userId, teamIds: [server.teamId], serverIds: [server.id] })
  const entry = launch.servers[0]
  if (!entry?.url) throw new EventSubscriptionError(`connect your ${server.name} account first (${launch.skipped[0]?.reason ?? `not connected`})`)
  return { url: entry.url, headers: Object.fromEntries(entry.headers.map((h) => [h.name, h.value])) }
}

const MAX_LIST_PAGES = 5

/** `events/list` of a server the instance reaches, as `userId` (every page,
 *  at most five). Null = the server does not advertise MCP events. */
export async function listUpstreamEvents(input: { userId: string; teamId: string; serverId: string }, db: Db = defaultDb): Promise<{ events: Record<string, unknown>[] | null; subscriptions: EventSubscriptionView[] }> {
  const server = await loadServer(db, input.teamId, input.serverId)
  const subscriptions = (await db.select().from(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.serverId, server.id))).map(subscriptionView)
  if (routeOf(server, input.userId) === `device`) return { events: null, subscriptions }
  const { url, headers } = await entryOf(db, server, input.userId)
  try {
    const events = await withUpstream(url, headers, async (client) => {
      const out: Record<string, unknown>[] = []
      let cursor: string | undefined
      for (let page = 0; page < MAX_LIST_PAGES; page++) {
        const list = await eventsRequest(client, `events/list`, cursor ? { cursor } : {})
        if (Array.isArray(list.events)) out.push(...(list.events as Record<string, unknown>[]))
        cursor = typeof list.nextCursor === `string` && list.nextCursor ? list.nextCursor : undefined
        if (!cursor) break
      }
      return out
    })
    return { events, subscriptions }
  } catch (e) {
    const error = upstreamError(e)
    if (error.message === `the server does not offer MCP events`) return { events: null, subscriptions }
    throw new EventSubscriptionError(`${server.name}: ${error.message}`)
  }
}

/** #EXP-2680: an app binding's subscription must name a server one of the
 *  app's declared upstreams resolves to (upstream.json `mapping`). */
async function assertAppBinding(db: Db, teamId: string, appId: string, serverId: string): Promise<void> {
  const [app] = await db
    .select({ package: apps.package, draftPackage: apps.draftPackage, express: apps.express, expressDraft: apps.expressDraft })
    .from(apps)
    .where(and(eq(apps.id, appId), eq(apps.teamId, teamId)))
    .limit(1)
  if (!app) throw new EventSubscriptionError(`app not found`)
  // #VAPP-327: the format 7 envelopes' upstreams when the app has them.
  const declared = [...new Set([...readerUpstreams(publishedReader(app)), ...readerUpstreams(headReader(app))])]
  for (const upstream of declared) {
    if ((await loadRoutedServer(teamId, upstream, appId, db))?.id === serverId) return
  }
  throw new EventSubscriptionError(`the app declares no upstream that this server fills`)
}

const argsKey = (args: Record<string, unknown>) => argsHash(args)

/** Subscribe `serverId`'s event `name` with `arguments` for the team (or an
 *  app binding), as the owner `userId` (the caller checks ownership). Same
 *  identity twice = the existing row. */
export async function subscribeUpstreamEvent(
  input: { userId: string; teamId: string; serverId: string; name: string; arguments?: Record<string, unknown>; appId?: string | null },
  db: Db = defaultDb,
  now: Date = new Date()
): Promise<EventSubscriptionView> {
  const server = await loadServer(db, input.teamId, input.serverId)
  const args = input.arguments ?? {}
  const appId = input.appId ?? null
  if (appId) await assertAppBinding(db, input.teamId, appId, server.id)
  const [existing] = await db
    .select()
    .from(mcpEventSubscriptions)
    .where(
      and(
        eq(mcpEventSubscriptions.serverId, server.id),
        appId ? eq(mcpEventSubscriptions.appId, appId) : sql`${mcpEventSubscriptions.appId} IS NULL`,
        eq(mcpEventSubscriptions.name, input.name),
        eq(mcpEventSubscriptions.argsKey, argsKey(args))
      )
    )
    .limit(1)
  if (existing && existing.status !== `failed`) return subscriptionView(existing)
  if (existing) await db.delete(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.id, existing.id))

  const route = routeOf(server, input.userId)
  let delivery: EventDelivery
  let entry: { url: string; headers: Record<string, string> } | null = null
  if (route === `device`) {
    // The device hub reads the descriptor itself (it holds the connection).
    delivery = `device`
  } else {
    entry = await entryOf(db, server, input.userId)
    const { events } = await listUpstreamEvents(input, db)
    if (!events) throw new EventSubscriptionError(`${server.name} does not offer MCP events`)
    const descriptor = events.find((event) => event.name === input.name)
    if (!descriptor) throw new EventSubscriptionError(`${server.name} lists no event ${input.name}`)
    const modes = Array.isArray(descriptor.delivery) ? descriptor.delivery.filter((mode): mode is string => typeof mode === `string`) : []
    delivery = eventDelivery(modes, `server`, ingressHttps())
  }
  if (delivery === `noDelivery`) {
    throw new EventSubscriptionError(
      `${server.name} offers ${input.name} only by a delivery this instance cannot take (it takes webhook on an https instance, or poll; push only from a device)`
    )
  }

  const id = crypto.randomUUID()
  const secret = delivery === `webhook` ? newUpstreamWebhookSecret() : null
  const [row] = await db
    .insert(mcpEventSubscriptions)
    .values({
      id,
      teamId: input.teamId,
      serverId: server.id,
      appId,
      userId: input.userId,
      name: input.name,
      arguments: args,
      argsKey: argsKey(args),
      delivery,
      status: delivery === `device` ? `active` : `pending`,
      secretCiphertext: secret ? sealSecret(secret, eventSubscriptionSlot(id)) : null,
    })
    .returning()
  if (delivery === `device` || !entry) return subscriptionView(row!)
  try {
    const answer = await withUpstream(entry.url, entry.headers, (client) =>
      delivery === `webhook`
        ? eventsRequest(client, `events/subscribe`, {
            name: input.name,
            arguments: args,
            delivery: { mode: `webhook`, url: upstreamWebhookUrl(id), secret },
            cursor: null,
            ttlMs: null,
          })
        : eventsRequest(client, `events/poll`, { name: input.name, arguments: args, cursor: null, maxEvents: UPSTREAM_EVENTS.poll.maxEvents })
    )
    const [updated] = await db
      .update(mcpEventSubscriptions)
      .set({
        status: `active`,
        cursor: typeof answer.cursor === `string` ? answer.cursor : null,
        upstreamId: typeof answer.id === `string` ? answer.id.slice(0, 255) : null,
        refreshBefore: typeof answer.refreshBefore === `string` ? new Date(answer.refreshBefore) : null,
        nextPollAt: delivery === `poll` ? new Date(now.getTime() + pollDelayMs(answer.nextPollMs as number | undefined)) : null,
        updatedAt: new Date(),
      })
      .where(eq(mcpEventSubscriptions.id, id))
      .returning()
    return subscriptionView(updated!)
  } catch (e) {
    await db.delete(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.id, id))
    throw new EventSubscriptionError(`${server.name}: ${upstreamError(e).message}`)
  }
}

/** Unsubscribe (the caller checks ownership): a webhook subscription tells
 *  the server first (best effort), then the row goes. */
export async function unsubscribeUpstreamEvent(input: { userId: string; teamId: string; subscriptionId: string }, db: Db = defaultDb): Promise<{ id: string }> {
  const [row] = await db
    .select()
    .from(mcpEventSubscriptions)
    .where(and(eq(mcpEventSubscriptions.id, input.subscriptionId), eq(mcpEventSubscriptions.teamId, input.teamId)))
    .limit(1)
  if (!row) throw new EventSubscriptionError(`subscription not found`)
  if (row.delivery === `webhook`) {
    try {
      const server = await loadServer(db, row.teamId, row.serverId)
      const entry = await entryOf(db, server, row.userId)
      await withUpstream(entry.url, entry.headers, (client) =>
        eventsRequest(client, `events/unsubscribe`, { name: row.name, arguments: row.arguments, delivery: { url: upstreamWebhookUrl(row.id) } })
      )
    } catch {
      // The row goes anyway: its deliveries now answer 410 and the server stops.
    }
  }
  await db.delete(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.id, row.id))
  return { id: row.id }
}

/** Re-emit one occurrence; false = dropped (a name we cannot carry) or a
 *  repeat (its idempotency key already emitted). */
export async function ingestOccurrence(server: { id: string; name: string; teamId: string }, occurrence: UpstreamOccurrence, db: Db = defaultDb): Promise<boolean> {
  const emit = upstreamOccurrence(server, occurrence)
  if (!emit) return false
  return db.transaction(async (tx) => {
    const [seen] = await tx
      .select({ id: events.id })
      .from(events)
      .where(and(eq(events.teamId, server.teamId), eq(events.idempotencyKey, emit.idempotencyKey)))
      .limit(1)
    if (seen) return false
    await emitEventInTx(tx, {
      teamId: server.teamId,
      name: emit.name,
      payload: emit.payload,
      emittedBy: { server: true },
      origin: emit.origin,
      idempotencyKey: emit.idempotencyKey,
    })
    return true
  })
}

async function markFailed(db: Db, id: string, message: string): Promise<void> {
  await db.update(mcpEventSubscriptions).set({ status: `failed`, error: message.slice(0, 500), updatedAt: new Date() }).where(eq(mcpEventSubscriptions.id, id))
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

const answer = (status: number, body: Record<string, unknown>) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": `application/json` } })
const refuse = (error: WebhookRefusal) => answer(webhookHttpStatus(error), { error })

/** The ingress: one webhook delivery (§Webhook-Based Delivery). */
export async function handleUpstreamWebhook(request: Request, subscriptionId: string, now: Date = new Date(), db: Db = defaultDb): Promise<Response> {
  if (!UUID.test(subscriptionId)) return refuse(`unknownSubscription`)
  const [row] = await db
    .select({ sub: mcpEventSubscriptions, serverName: mcpServers.name })
    .from(mcpEventSubscriptions)
    .innerJoin(mcpServers, eq(mcpServers.id, mcpEventSubscriptions.serverId))
    .where(and(eq(mcpEventSubscriptions.id, subscriptionId), eq(mcpEventSubscriptions.delivery, `webhook`)))
    .limit(1)
  const secret = row?.sub.secretCiphertext ? openSecret(row.sub.secretCiphertext, eventSubscriptionSlot(row.sub.id)) : null
  if (!row || !secret) return refuse(`unknownSubscription`)
  const sub = row.sub
  const declared = Number(request.headers.get(`content-length`) ?? `0`)
  if (declared > UPSTREAM_EVENTS.webhook.bodyMax) return refuse(`tooLarge`)
  const raw = new Uint8Array(await request.arrayBuffer())
  if (raw.byteLength > UPSTREAM_EVENTS.webhook.bodyMax) return refuse(`tooLarge`)
  const body = new TextDecoder().decode(raw)
  const names = UPSTREAM_EVENTS.webhook.headers
  const headers = Object.fromEntries(Object.values(names).map((name) => [name, request.headers.get(name)]))
  const refused = verifyStandardWebhook({ headers, body, secret, now: Math.floor(now.getTime() / 1000) })
  if (refused) return refuse(refused)
  let parsed: unknown
  try {
    parsed = JSON.parse(body)
  } catch {
    return refuse(`notJson`)
  }
  const given = headers[names.subscription]
  if (sub.upstreamId && given !== sub.upstreamId) return refuse(`subscriptionMismatch`)
  const kind = webhookBody(parsed)
  switch (kind.kind) {
    case `verification`:
      return answer(webhookHttpStatus(`accepted`), { challenge: kind.challenge })
    case `gap`:
      await db.update(mcpEventSubscriptions).set({ cursor: kind.cursor, updatedAt: now }).where(eq(mcpEventSubscriptions.id, sub.id))
      return answer(webhookHttpStatus(`accepted`), {})
    case `terminated`:
      await markFailed(db, sub.id, typeof kind.error.message === `string` ? kind.error.message : `the server ended the subscription`)
      return answer(webhookHttpStatus(`accepted`), {})
    case `event`:
      await ingestOccurrence({ id: sub.serverId, name: row.serverName, teamId: sub.teamId }, kind.occurrence, db)
      if (kind.occurrence.cursor) await db.update(mcpEventSubscriptions).set({ cursor: kind.occurrence.cursor }).where(eq(mcpEventSubscriptions.id, sub.id))
      return answer(webhookHttpStatus(`accepted`), {})
    default:
      return refuse(`invalid`)
  }
}

/** The watchdog: poll every due `poll` subscription (and re-subscribe every
 *  webhook one due for its refresh). Never throws for one row. */
export async function runUpstreamEventSubscriptions(now: Date = new Date(), db: Db = defaultDb): Promise<{ polled: number; emitted: number; refreshed: number; failed: number }> {
  const out = { polled: 0, emitted: 0, refreshed: 0, failed: 0 }
  const due = await db
    .select({ sub: mcpEventSubscriptions, server: mcpServers })
    .from(mcpEventSubscriptions)
    .innerJoin(mcpServers, eq(mcpServers.id, mcpEventSubscriptions.serverId))
    .where(
      or(
        and(eq(mcpEventSubscriptions.delivery, `poll`), lte(mcpEventSubscriptions.nextPollAt, now)),
        and(eq(mcpEventSubscriptions.delivery, `webhook`), eq(mcpEventSubscriptions.status, `active`), isNotNull(mcpEventSubscriptions.refreshBefore))
      )
    )
    .limit(25)
  for (const { sub, server } of due) {
    if (sub.delivery === `webhook` && !refreshDue(sub.refreshBefore, now)) continue
    const serverRow = { id: server.id, teamId: server.teamId, name: server.name, transport: server.transport, deviceId: null, deviceOwnerId: null }
    try {
      const entry = await entryOf(db, serverRow, sub.userId)
      if (sub.delivery === `webhook`) {
        const secret = sub.secretCiphertext ? openSecret(sub.secretCiphertext, eventSubscriptionSlot(sub.id)) : null
        if (!secret) throw new EventSubscriptionError(`the webhook secret no longer opens`)
        const result = await withUpstream(entry.url, entry.headers, (client) =>
          eventsRequest(client, `events/subscribe`, {
            name: sub.name,
            arguments: sub.arguments,
            delivery: { mode: `webhook`, url: upstreamWebhookUrl(sub.id), secret },
            cursor: sub.cursor,
            ttlMs: null,
          })
        )
        await db
          .update(mcpEventSubscriptions)
          .set({
            refreshBefore: typeof result.refreshBefore === `string` ? new Date(result.refreshBefore) : null,
            upstreamId: typeof result.id === `string` ? result.id.slice(0, 255) : sub.upstreamId,
            updatedAt: now,
          })
          .where(eq(mcpEventSubscriptions.id, sub.id))
        out.refreshed++
        continue
      }
      const polled = await withUpstream(entry.url, entry.headers, async (client) => {
        let cursor = sub.cursor
        let nextPollMs: unknown
        let emitted = 0
        for (let page = 0; page < UPSTREAM_EVENTS.poll.maxPages; page++) {
          const result = await eventsRequest(client, `events/poll`, { name: sub.name, arguments: sub.arguments, cursor, maxEvents: UPSTREAM_EVENTS.poll.maxEvents })
          for (const event of Array.isArray(result.events) ? result.events : []) {
            const kind = webhookBody(event)
            if (kind.kind === `event` && (await ingestOccurrence({ id: server.id, name: server.name, teamId: server.teamId }, kind.occurrence, db))) emitted++
          }
          if (typeof result.cursor === `string`) cursor = result.cursor
          nextPollMs = result.nextPollMs
          if (result.hasMore !== true) break
        }
        return { cursor, nextPollMs, emitted }
      })
      await db
        .update(mcpEventSubscriptions)
        .set({ cursor: polled.cursor, status: `active`, error: null, nextPollAt: new Date(now.getTime() + pollDelayMs(polled.nextPollMs as number | undefined)), updatedAt: now })
        .where(eq(mcpEventSubscriptions.id, sub.id))
      out.polled++
      out.emitted += polled.emitted
    } catch (e) {
      out.failed++
      const message = e instanceof EventSubscriptionError ? e.message : upstreamError(e).message
      await db
        .update(mcpEventSubscriptions)
        .set({
          status: `failed`,
          error: message.slice(0, 500),
          nextPollAt: sub.delivery === `poll` ? new Date(now.getTime() + UPSTREAM_EVENTS.poll.maxMs) : sub.nextPollAt,
          updatedAt: now,
        })
        .where(eq(mcpEventSubscriptions.id, sub.id))
    }
  }
  return out
}

/** A device's subscription row (`mcpServers.deviceEventSubscriptions`). */
export interface DeviceEventSubscription {
  id: string
  serverId: string
  server: ResolvedMcpServer | null
  skipped: string | null
  name: string
  arguments: Record<string, unknown>
  cursor: string | null
}

/** The `device` subscriptions of servers routed to the caller's device
 *  `steerDeviceId` whose member is the caller, each with the server
 *  resolved with the caller's own credential. */
export async function deviceEventSubscriptions(input: { userId: string; steerDeviceId: string }, db: Db = defaultDb): Promise<DeviceEventSubscription[]> {
  const rows = await db
    .select({ sub: mcpEventSubscriptions, teamId: mcpServers.teamId })
    .from(mcpEventSubscriptions)
    .innerJoin(mcpServers, eq(mcpServers.id, mcpEventSubscriptions.serverId))
    .innerJoin(devices, eq(devices.id, mcpServers.deviceId))
    .where(
      and(
        eq(mcpEventSubscriptions.delivery, `device`),
        eq(mcpEventSubscriptions.userId, input.userId),
        eq(devices.userId, input.userId),
        eq(devices.deviceId, input.steerDeviceId)
      )
    )
  const out: DeviceEventSubscription[] = []
  for (const { sub, teamId } of rows) {
    const launch = await resolveForLaunch(db, { userId: input.userId, teamIds: [teamId], serverIds: [sub.serverId] })
    out.push({
      id: sub.id,
      serverId: sub.serverId,
      server: launch.servers[0] ?? null,
      skipped: launch.servers[0] ? null : (launch.skipped[0]?.reason ?? `not connected`),
      name: sub.name,
      arguments: sub.arguments,
      cursor: sub.cursor,
    })
  }
  return out
}

/** One forwarded batch of a device's stream (hub.json `events` forwards):
 *  null = not the caller's subscription on that device (NOT_FOUND alike). */
export async function deviceEvents(
  input: { userId: string; steerDeviceId: string; subscriptionId: string; items: StreamForward[]; cursor: string | null },
  db: Db = defaultDb
): Promise<{ accepted: number } | null> {
  const [row] = await db
    .select({ sub: mcpEventSubscriptions, server: mcpServers })
    .from(mcpEventSubscriptions)
    .innerJoin(mcpServers, eq(mcpServers.id, mcpEventSubscriptions.serverId))
    .innerJoin(devices, eq(devices.id, mcpServers.deviceId))
    .where(
      and(
        eq(mcpEventSubscriptions.id, input.subscriptionId),
        eq(mcpEventSubscriptions.delivery, `device`),
        eq(mcpEventSubscriptions.userId, input.userId),
        eq(devices.userId, input.userId),
        eq(devices.deviceId, input.steerDeviceId)
      )
    )
    .limit(1)
  if (!row) return null
  const server = { id: row.server.id, name: row.server.name, teamId: row.server.teamId }
  let accepted = 0
  // The stream's own cursor wins; else the batch's last one.
  let cursor = row.sub.cursor
  for (const item of input.items) {
    if (item.kind === `event`) {
      if (await ingestOccurrence(server, item, db)) accepted++
      if (item.cursor) cursor = item.cursor
    } else if (item.kind === `gap`) {
      cursor = item.cursor
    } else if (item.kind === `terminated`) {
      await markFailed(db, row.sub.id, typeof item.error.message === `string` ? item.error.message : `the server ended the subscription`)
      return { accepted }
    }
  }
  await db
    .update(mcpEventSubscriptions)
    .set({ cursor: input.cursor ?? cursor, status: `active`, error: null, updatedAt: new Date() })
    .where(eq(mcpEventSubscriptions.id, row.sub.id))
  return { accepted }
}
