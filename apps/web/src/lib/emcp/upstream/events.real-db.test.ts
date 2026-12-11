// @vitest-environment node
// #EXP-2680 (event core P5, @exp/emcp upstream.json `events`): upstream MCP
// events into the team event log, against the REAL migrated Postgres and a
// fake MCP 2026-07-28 server (test-provider `fakeEventsServer`): a poll
// subscription, a webhook subscription (the verification answered inside
// events/subscribe, Standard Webhooks signatures, gap / terminated / replay,
// 410 once gone) and a device subscription forwarded by the hub.
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest"
import { and, eq, inArray, like, sql } from "drizzle-orm"
import { standardWebhookSignature } from "@exp/emcp/upstream-events"
import { db } from "@/db/connection"
import { devices, events, mcpEventSubscriptions, mcpServers, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { eventSubscriptionSlot, openSecret } from "@/lib/emcp/vault"
import { EVENTS_URL, fakeEventsServer } from "@/lib/emcp/upstream/test-provider"
import {
  deviceEventSubscriptions,
  deviceEvents,
  handleUpstreamWebhook,
  ingestOccurrence,
  runUpstreamEventSubscriptions,
  subscribeUpstreamEvent,
  unsubscribeUpstreamEvent,
} from "@/lib/emcp/upstream/events"

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'mcp_event_subscriptions') AS ok
`)
if (!ready.ok) console.info(`[events.real-db] skipped: ${ready.reason}`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
const previousUrl = process.env.BETTER_AUTH_URL
// The vault seals the whsec_ secret (derived key off the auth secret).
process.env.BETTER_AUTH_SECRET ??= `upstream-events-real-db-test-secret-0123456789`

beforeAll(() => {
  process.env.BETTER_AUTH_URL = `https://app.example.test`
})

afterEach(() => vi.unstubAllGlobals())

afterAll(async () => {
  process.env.BETTER_AUTH_URL = previousUrl
  if (!ready.ok) return
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

async function user(): Promise<string> {
  const id = `upstream-events-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@events.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function world(device = false) {
  const owner = await user()
  const [team] = await db.insert(teams).values({ name: `Events`, slug: `events-${id8()}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.teams.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner, role: `owner` })
  const steerDeviceId = `steer-${id8()}`
  const [row] = device
    ? await db.insert(devices).values({ userId: owner, deviceId: steerDeviceId, label: `homelab`, kind: `server` }).returning({ id: devices.id })
    : [null]
  const [server] = await db
    .insert(mcpServers)
    .values(
      device
        ? { teamId, name: `Home Assistant`, transport: `stdio`, command: `ha-mcp`, auth: `none`, deviceId: row!.id }
        : { teamId, name: `linear`, transport: `http`, url: EVENTS_URL, auth: `none` }
    )
    .returning({ id: mcpServers.id })
  return { owner, teamId, serverId: server!.id, steerDeviceId }
}

const teamEvents = (teamId: string) =>
  db.select().from(events).where(and(eq(events.teamId, teamId), like(events.name, `upstream.%`)))

function signed(id: string, secret: string, body: unknown, opts: { messageId?: string; subscription?: string | null; at?: number; bad?: boolean } = {}): Request {
  const text = JSON.stringify(body)
  const messageId = opts.messageId ?? `msg_${id8()}`
  const timestamp = String(opts.at ?? Math.floor(Date.now() / 1000))
  const signature = opts.bad ? `v1,${Buffer.alloc(32).toString(`base64`)}` : `v1,${standardWebhookSignature(secret, messageId, timestamp, text)}`
  const headers: Record<string, string> = { "content-type": `application/json`, "webhook-id": messageId, "webhook-timestamp": timestamp, "webhook-signature": signature }
  if (opts.subscription !== null) headers[`x-mcp-subscription-id`] = opts.subscription ?? `sub_1`
  return new Request(`https://app.example.test/api/mcp-events/${id}`, { method: `POST`, headers, body: text })
}

const occurrence = (n: number) => ({ eventId: `evt-${n}`, name: `issue.created`, timestamp: `2026-12-09T10:00:0${n}Z`, data: { id: `LIN-${n}` } })

describe.skipIf(!ready.ok)(`upstream MCP events (real db)`, () => {
  it(`poll: subscribe from now, re-emit each occurrence once, keep the cursor`, async () => {
    const w = await world()
    const server = fakeEventsServer({ delivery: [`poll`] })
    server.occurrences.push(occurrence(0))
    vi.stubGlobal(`fetch`, server.fetch)
    const sub = await subscribeUpstreamEvent({ userId: w.owner, teamId: w.teamId, serverId: w.serverId, name: `issue.created` })
    expect(sub).toMatchObject({ delivery: `poll`, status: `active`, appId: null })
    // The same identity again is the same row.
    expect((await subscribeUpstreamEvent({ userId: w.owner, teamId: w.teamId, serverId: w.serverId, name: `issue.created` })).id).toBe(sub.id)

    server.occurrences.push(occurrence(1), occurrence(2))
    const later = new Date(Date.now() + 120_000)
    expect(await runUpstreamEventSubscriptions(later)).toMatchObject({ polled: 1, emitted: 2 })
    const rows = await teamEvents(w.teamId)
    expect(rows.map((r) => r.name)).toEqual([`upstream.linear.issue.created`, `upstream.linear.issue.created`])
    expect(rows.map((r) => r.idempotencyKey).sort()).toEqual([`upstream:${w.serverId}:evt-1`, `upstream:${w.serverId}:evt-2`])
    expect(rows[0]!.origin).toBe(`upstream:${w.serverId}`)
    expect(rows[0]!.payload).toMatchObject({ serverId: w.serverId, server: `linear`, name: `issue.created` })

    // Nothing new: the cursor moved; a repeated occurrence is a no-op.
    expect(await runUpstreamEventSubscriptions(new Date(Date.now() + 240_000))).toMatchObject({ polled: 1, emitted: 0 })
    await ingestOccurrence({ id: w.serverId, name: `linear`, teamId: w.teamId }, occurrence(1))
    expect(await teamEvents(w.teamId)).toHaveLength(2)
    const polls = server.requests.filter((r) => r.body.method === `events/poll`)
    expect((polls.at(-1)!.body.params as { cursor: string }).cursor).toBe(`c-3`)
  })

  it(`webhook: verified inside subscribe, signed deliveries, gap, terminated, 410 once gone`, async () => {
    const w = await world()
    const server = fakeEventsServer({ delivery: [`poll`, `webhook`] })
    let verified: unknown = null
    server.verify = async (params) => {
      const url = (params.delivery as { url: string; secret: string }).url
      const id = url.split(`/`).pop()!
      const answer = await handleUpstreamWebhook(signed(id, (params.delivery as { secret: string }).secret, { type: `verification`, challenge: `ch-1` }, { subscription: null }), id)
      verified = { status: answer.status, body: await answer.json() }
    }
    vi.stubGlobal(`fetch`, server.fetch)
    const sub = await subscribeUpstreamEvent({ userId: w.owner, teamId: w.teamId, serverId: w.serverId, name: `issue.created`, arguments: { team: `ENG` } })
    expect(sub).toMatchObject({ delivery: `webhook`, status: `active`, arguments: { team: `ENG` } })
    expect(verified).toEqual({ status: 200, body: { challenge: `ch-1` } })
    const subscribe = server.subscribed[0]!
    expect(subscribe).toMatchObject({ name: `issue.created`, arguments: { team: `ENG` }, cursor: null, ttlMs: null })
    const delivery = subscribe.delivery as { mode: string; url: string; secret: string }
    expect(delivery.mode).toBe(`webhook`)
    expect(delivery.url).toBe(`https://app.example.test/api/mcp-events/${sub.id}`)
    expect(delivery.secret).toMatch(/^whsec_/)
    const [row] = await db.select().from(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.id, sub.id))
    expect(row!.upstreamId).toBe(`sub_1`)
    expect(row!.secretCiphertext).not.toContain(`whsec_`)
    expect(openSecret(row!.secretCiphertext!, eventSubscriptionSlot(sub.id))).toBe(delivery.secret)
    const secret = delivery.secret

    const event = { ...occurrence(5), cursor: `c-9` }
    expect((await handleUpstreamWebhook(signed(sub.id, secret, event, { messageId: `msg_a` }), sub.id)).status).toBe(200)
    // A retry of the same message: still 200, still one event.
    expect((await handleUpstreamWebhook(signed(sub.id, secret, event, { messageId: `msg_a` }), sub.id)).status).toBe(200)
    expect((await teamEvents(w.teamId)).map((r) => r.idempotencyKey)).toEqual([`upstream:${w.serverId}:evt-5`])

    expect((await handleUpstreamWebhook(signed(sub.id, secret, event, { bad: true }), sub.id)).status).toBe(401)
    expect((await handleUpstreamWebhook(signed(sub.id, secret, event, { at: Math.floor(Date.now() / 1000) - 600 }), sub.id)).status).toBe(401)
    expect((await handleUpstreamWebhook(signed(sub.id, secret, event, { subscription: `sub_other` }), sub.id)).status).toBe(401)
    expect((await handleUpstreamWebhook(signed(sub.id, secret, { type: `nonsense` }), sub.id)).status).toBe(400)

    expect((await handleUpstreamWebhook(signed(sub.id, secret, { type: `gap`, cursor: `c-20` }), sub.id)).status).toBe(200)
    expect((await db.select().from(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.id, sub.id)))[0]!.cursor).toBe(`c-20`)
    expect((await handleUpstreamWebhook(signed(sub.id, secret, { type: `terminated`, error: { code: -32024, message: `Forbidden` } }), sub.id)).status).toBe(200)
    expect((await db.select().from(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.id, sub.id)))[0]).toMatchObject({ status: `failed`, error: `Forbidden` })

    await unsubscribeUpstreamEvent({ userId: w.owner, teamId: w.teamId, subscriptionId: sub.id })
    expect(server.unsubscribed[0]).toMatchObject({ name: `issue.created`, arguments: { team: `ENG` }, delivery: { url: delivery.url } })
    expect((await handleUpstreamWebhook(signed(sub.id, secret, event), sub.id)).status).toBe(410)
  })

  it(`an event the server does not list, or a server without events, is refused`, async () => {
    const w = await world()
    vi.stubGlobal(`fetch`, fakeEventsServer().fetch)
    await expect(subscribeUpstreamEvent({ userId: w.owner, teamId: w.teamId, serverId: w.serverId, name: `deal.won` })).rejects.toThrow(`lists no event deal.won`)
    vi.stubGlobal(`fetch`, fakeEventsServer({ events: false }).fetch)
    await expect(subscribeUpstreamEvent({ userId: w.owner, teamId: w.teamId, serverId: w.serverId, name: `issue.created` })).rejects.toThrow(`does not offer MCP events`)
    vi.stubGlobal(`fetch`, fakeEventsServer({ delivery: [`push`] }).fetch)
    await expect(subscribeUpstreamEvent({ userId: w.owner, teamId: w.teamId, serverId: w.serverId, name: `issue.created` })).rejects.toThrow(`cannot take`)
    expect(await db.select().from(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.teamId, w.teamId))).toEqual([])
  })

  it(`device: the owner's device lists it and forwards its stream; nobody else`, async () => {
    const w = await world(true)
    const other = await user()
    const sub = await subscribeUpstreamEvent({ userId: w.owner, teamId: w.teamId, serverId: w.serverId, name: `light.on` })
    expect(sub).toMatchObject({ delivery: `device`, status: `active` })
    const listed = await deviceEventSubscriptions({ userId: w.owner, steerDeviceId: w.steerDeviceId })
    expect(listed).toEqual([
      expect.objectContaining({ id: sub.id, serverId: w.serverId, name: `light.on`, cursor: null, skipped: null, server: expect.objectContaining({ transport: `stdio`, command: `ha-mcp` }) }),
    ])
    expect(await deviceEventSubscriptions({ userId: other, steerDeviceId: w.steerDeviceId })).toEqual([])
    expect(await deviceEventSubscriptions({ userId: w.owner, steerDeviceId: `steer-other` })).toEqual([])

    const items = [
      { kind: `gap` as const, cursor: `c-1` },
      { kind: `event` as const, eventId: `e-1`, name: `light.on`, timestamp: `2026-12-09T10:00:00Z`, data: { room: `kitchen` }, cursor: `c-2` },
    ]
    expect(await deviceEvents({ userId: other, steerDeviceId: w.steerDeviceId, subscriptionId: sub.id, items, cursor: `c-2` })).toBeNull()
    expect(await deviceEvents({ userId: w.owner, steerDeviceId: w.steerDeviceId, subscriptionId: sub.id, items, cursor: `c-2` })).toEqual({ accepted: 1 })
    expect(await deviceEvents({ userId: w.owner, steerDeviceId: w.steerDeviceId, subscriptionId: sub.id, items, cursor: `c-2` })).toEqual({ accepted: 0 })
    expect((await teamEvents(w.teamId)).map((r) => r.name)).toEqual([`upstream.home-assistant.light.on`])
    expect((await db.select().from(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.id, sub.id)))[0]!.cursor).toBe(`c-2`)
    await deviceEvents({ userId: w.owner, steerDeviceId: w.steerDeviceId, subscriptionId: sub.id, items: [{ kind: `terminated`, error: { message: `gone` } }], cursor: null })
    expect((await db.select().from(mcpEventSubscriptions).where(eq(mcpEventSubscriptions.id, sub.id)))[0]).toMatchObject({ status: `failed`, error: `gone` })
  })
})
