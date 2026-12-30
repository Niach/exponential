// @vitest-environment node
// #EXP-2679 (event core P3): SEP-3415 webhook delivery and MCP 2026-07-28
// `subscriptions/listen` against the REAL migrated Postgres, through the
// /api/mcp route as an external 2026-07-28 host, delivering to a local
// HTTPS receiver (a self-signed certificate made for the run; this process
// alone skips verifying it). CLOUD_INSTANCE is unset, so 127.0.0.1 is a
// legitimate (self-host) target.
import { execFileSync } from "node:child_process"
import { createHmac } from "node:crypto"
import { mkdtempSync, readFileSync, rmSync } from "node:fs"
import { createServer, type Server } from "node:https"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { hashOAuthToken } from "@/lib/auth/oauth-token-hash"
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import protocol from "@exp/emcp/fixtures/protocol.json" with { type: "json" }
import { EVENTS_ERRORS, EVENTS_EXTENSION, SUBSCRIPTION_ID_META, webhookSubscriptionId } from "@exp/emcp/events"
import { db } from "@/db/connection"
import { boards, eventWebhookDeliveries, eventWebhookSubscriptions, mcpSignIns, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/conversion/events`, () => ({ recordConversionEvent: async () => {} }))

const ready = await probeRealDb(`SELECT to_regclass('event_webhook_deliveries') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[events-webhooks.real-db] skipped: ${ready.reason}`)
const openssl = (() => {
  try {
    execFileSync(`openssl`, [`version`], { stdio: `ignore` })
    return true
  } catch {
    return false
  }
})()

const { Route } = await import(`@/routes/api/mcp`)
const post = (Route.options.server as { handlers: { POST: (ctx: { request: Request }) => Promise<Response> } }).handlers.POST
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)
const { emitEventInTx } = await import(`@/lib/events`)
const { enqueueWebhookEvents, deliverDueWebhooks, subscribeWebhook, unsubscribeWebhook } = await import(`@/lib/events-webhooks`)
const { serveSubscriptionsListen } = await import(`@/lib/emcp/subscriptions-listen`)
const { FULL_ACCESS } = await import(`@/lib/emcp/scope`)
const { exponentialToolProvider } = await import(`@/lib/emcp/gate`)

const MODERN = `2026-07-28`
const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[], clients: [] as string[] }
const SECRET = `whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw`
const SECRET_2 = `whsec_${Buffer.alloc(32, 7).toString(`base64`)}`

async function world() {
  const userId = `wh-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${userId}, 'Tester', ${`${userId}@wh.test`}, true, false, now(), now())
  `)
  made.users.push(userId)
  const [team] = await db.insert(teams).values({ name: `Hooks`, slug: `wh-${id8()}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId, role: `owner` })
  invalidateMembershipCaches()
  const clientId = `client-${id8()}`
  await db.execute(sql`
    INSERT INTO oauth2_clients (id, name, client_id, redirect_uris, token_endpoint_auth_method, disabled, created_at, updated_at)
    VALUES (${clientId}, 'Claude Code', ${clientId}, ARRAY['http://localhost/cb'], 'none', false, now(), now())
  `)
  made.clients.push(clientId)
  const token = `tok-${crypto.randomUUID()}`
  await db.execute(sql`
    INSERT INTO oauth2_access_tokens (id, token, client_id, authorization_code_id, user_id, scopes, expires_at, created_at)
    VALUES (${`at-${id8()}`}, ${hashOAuthToken(token)}, ${clientId}, ${clientId}, ${userId}, ARRAY['openid'], now() + interval '1 hour', now())
  `)
  const [signIn] = await db.insert(mcpSignIns).values({ userId, clientId, authorizationCodeId: clientId, kind: `builtin`, teamIds: [team!.id] }).returning({ id: mcpSignIns.id })
  const [board] = await db.insert(boards).values({ teamId: team!.id, name: `Core`, slug: `core-${id8()}`, prefix: `WH` }).returning({ id: boards.id })
  return { token, userId, clientId, signInId: signIn!.id, teamId: team!.id, boardId: board!.id }
}

const envelope = () => ({
  [protocol.metaKeys.protocolVersion]: MODERN,
  [protocol.metaKeys.clientInfo]: { name: `claude-code`, version: `2.1.332` },
  [protocol.metaKeys.clientCapabilities]: { extensions: { [EVENTS_EXTENSION]: {} } },
})

type Rpc = { result?: Record<string, any>; error?: { code: number; message: string; data?: any } }
let rpcId = 0

function request(token: string, method: string, params: Record<string, unknown>, id: number, signal?: AbortSignal): Request {
  const headers: Record<string, string> = {
    authorization: `Bearer ${token}`,
    "content-type": `application/json`,
    accept: `application/json, text/event-stream`,
    "mcp-protocol-version": MODERN,
    "mcp-method": method,
  }
  if (typeof params.name === `string`) headers[`mcp-name`] = params.name
  return new Request(`http://localhost/api/mcp`, {
    method: `POST`,
    headers,
    signal,
    body: JSON.stringify({ jsonrpc: `2.0`, id, method, params: { ...params, _meta: envelope() } }),
  })
}

async function rpc(token: string, method: string, params: Record<string, unknown> = {}): Promise<Rpc> {
  const response = await post({ request: request(token, method, params, ++rpcId) })
  const text = await response.text()
  return (text.includes(`data:`) ? JSON.parse(text.split(`\n`).find((line) => line.startsWith(`data:`))!.slice(5)) : JSON.parse(text)) as Rpc
}

const emit = (teamId: string, name: string, payload: Record<string, unknown>) =>
  db.transaction((tx) => emitEventInTx(tx, { teamId, name, payload, emittedBy: { server: true } }))

// ── the receiver ──────────────────────────────────────────────────────

interface Received {
  path: string
  headers: Record<string, string>
  body: string
  json: any
}
const received: Received[] = []
/** Per path: the statuses to answer events with, in turn (then 200). */
const script = new Map<string, number[]>()
let server: Server | null = null
let base = ``
let dir = ``

function signed(secret: string, r: Received): boolean {
  const key = Buffer.from(secret.slice(`whsec_`.length), `base64`)
  const want = `v1,${createHmac(`sha256`, key).update(`${r.headers[`webhook-id`]}.${r.headers[`webhook-timestamp`]}.${r.body}`).digest(`base64`)}`
  return (r.headers[`webhook-signature`] ?? ``).split(` `).includes(want)
}

beforeAll(async () => {
  if (!ready.ok || !openssl) return
  process.env.NODE_TLS_REJECT_UNAUTHORIZED = `0`
  delete process.env.CLOUD_INSTANCE
  dir = mkdtempSync(join(tmpdir(), `exp2679-`))
  execFileSync(
    `openssl`,
    [`req`, `-x509`, `-newkey`, `ec`, `-pkeyopt`, `ec_paramgen_curve:prime256v1`, `-nodes`, `-keyout`, join(dir, `key.pem`), `-out`, join(dir, `cert.pem`), `-days`, `1`, `-subj`, `/CN=127.0.0.1`],
    { stdio: `ignore` }
  )
  server = createServer({ key: readFileSync(join(dir, `key.pem`)), cert: readFileSync(join(dir, `cert.pem`)) }, (req, res) => {
    const chunks: Buffer[] = []
    req.on(`data`, (c: Buffer) => chunks.push(c))
    req.on(`end`, () => {
      const body = Buffer.concat(chunks).toString(`utf8`)
      const r: Received = { path: req.url ?? ``, headers: req.headers as Record<string, string>, body, json: JSON.parse(body) }
      received.push(r)
      if (r.json.type === `verification`) {
        res.writeHead(200, { "content-type": `application/json` })
        res.end(JSON.stringify({ challenge: r.path.includes(`badchallenge`) ? `not-it` : r.json.challenge }))
        return
      }
      const status = script.get(r.path)?.shift() ?? 200
      res.writeHead(status)
      res.end()
    })
  })
  await new Promise<void>((resolve) => server!.listen(0, `127.0.0.1`, resolve))
  base = `https://127.0.0.1:${(server.address() as { port: number }).port}`
})

afterAll(async () => {
  server?.close()
  if (dir) rmSync(dir, { recursive: true, force: true })
  if (!ready.ok) return
  if (made.clients.length) await db.execute(sql`DELETE FROM oauth2_clients WHERE client_id IN ${sql.raw(`('${made.clients.join(`','`)}')`)}`)
  if (made.teams.length) await db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`)
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

const subscribe = (w: { token: string }, path: string, extra: Record<string, unknown> = {}) =>
  rpc(w.token, `events/subscribe`, {
    name: `issue.updated`,
    arguments: {},
    delivery: { mode: `webhook`, url: `${base}${path}`, secret: SECRET },
    cursor: null,
    ...extra,
  })

const at = (path: string) => received.filter((r) => r.path === path)

// #EXP-2701: CI runs the real-DB files side by side on ONE database; a row is
// read only once every older transaction has finished (the horizon,
// events-feed.ts), so another file's open transaction delays it. Enqueue
// until the user's outbox has the rows, never assume one pass sees them.
vi.setConfig({ testTimeout: 60_000 })
async function enqueueFor(userId: string, count = 1): Promise<void> {
  const deadline = Date.now() + 45_000
  while ((await deliveriesOf(userId)).length < count && Date.now() < deadline) {
    await enqueueWebhookEvents()
    if ((await deliveriesOf(userId)).length >= count) return
    await new Promise((resolve) => setTimeout(resolve, 100))
  }
}
const deliveriesOf = async (userId: string) =>
  db
    .select({ status: eventWebhookDeliveries.status, attempts: eventWebhookDeliveries.attempts, kind: eventWebhookDeliveries.kind, lastError: eventWebhookDeliveries.lastError })
    .from(eventWebhookDeliveries)
    .innerJoin(eventWebhookSubscriptions, eq(eventWebhookSubscriptions.id, eventWebhookDeliveries.subscriptionId))
    .where(eq(eventWebhookSubscriptions.userId, userId))

describe.skipIf(!ready.ok || !openssl)(`/api/mcp events/subscribe (real db, #EXP-2679)`, () => {
  it(`subscribe is idempotent by key, derives a stable id, verifies the endpoint once and refreshes in place`, async () => {
    const w = await world()
    const path = `/hooks/idem-${id8()}`
    const first = await subscribe(w, path, { ttlMs: null })
    expect(first.error).toBeUndefined()
    expect(first.result).toMatchObject({ resultType: `complete`, refreshBefore: null, truncated: false })
    expect(first.result!.id).toBe(webhookSubscriptionId(`${w.userId}|${w.signInId}`, `${base}${path}`, `issue.updated`, {}))
    expect(typeof first.result!.cursor).toBe(`string`)
    const verifications = at(path).filter((r) => r.json.type === `verification`)
    expect(verifications).toHaveLength(1)
    expect(verifications[0]!.headers[`webhook-id`]).toMatch(/^msg_verification_[A-Za-z0-9_-]+$/)
    expect(verifications[0]!.headers[`x-mcp-subscription-id`]).toBe(first.result!.id)
    expect(signed(SECRET, verifications[0]!)).toBe(true)

    const again = await subscribe(w, path, { ttlMs: 3_600_000, delivery: { mode: `webhook`, url: `${base}${path}`, secret: SECRET_2 } })
    expect(again.result!.id).toBe(first.result!.id)
    expect(Date.parse(again.result!.refreshBefore)).toBeGreaterThan(Date.now() + 3_500_000)
    expect(again.result!.deliveryStatus).toMatchObject({ active: true, lastDeliveryAt: null, lastError: null })
    expect(at(path).filter((r) => r.json.type === `verification`)).toHaveLength(1)
    const rows = await db.select().from(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.userId, w.userId))
    expect(rows).toHaveLength(1)
    expect(rows[0]!.previousSecretCiphertext).not.toBeNull()

    // The rotation dual-signs: a delivery verifies under either secret.
    await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: w.boardId, fields: [`title`] })
    await enqueueFor(w.userId)
    await deliverDueWebhooks()
    const event = at(path).find((r) => r.json.eventId)!
    expect(event.headers[`webhook-signature`]!.split(` `)).toHaveLength(2)
    expect(signed(SECRET, event)).toBe(true)
    expect(signed(SECRET_2, event)).toBe(true)
  })

  it(`two connections of one client subscribe the same key side by side; ending one leaves the other's`, async () => {
    const w = await world()
    const path = `/hooks/two-${id8()}`
    const token = `tok-${crypto.randomUUID()}`
    await db.execute(sql`
      INSERT INTO oauth2_access_tokens (id, token, client_id, authorization_code_id, user_id, scopes, expires_at, created_at)
      VALUES (${`at-${id8()}`}, ${hashOAuthToken(token)}, ${w.clientId}, ${`${w.clientId}-2`}, ${w.userId}, ARRAY['openid'], now() + interval '1 hour', now())
    `)
    const [second] = await db.insert(mcpSignIns).values({ userId: w.userId, clientId: w.clientId, authorizationCodeId: `${w.clientId}-2`, allTeams: true }).returning({ id: mcpSignIns.id })
    const [a, b] = [await subscribe(w, path), await subscribe({ ...w, token }, path)]
    expect(a.result!.id).not.toBe(b.result!.id)
    await db.delete(mcpSignIns).where(eq(mcpSignIns.id, second!.id))
    await enqueueWebhookEvents()
    const rows = await db.select().from(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.userId, w.userId))
    expect(rows.map((r) => [r.signInId, r.terminatedAt === null]).sort()).toEqual([[w.signInId, true], [second!.id, false]].sort())
  })

  it(`a connection whose sign-in ran out stops receiving`, async () => {
    const w = await world()
    const path = `/hooks/over-${id8()}`
    expect((await subscribe(w, path, { ttlMs: null })).error).toBeUndefined()
    const ended = async () => {
      await enqueueWebhookEvents()
      return (await db.select().from(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.userId, w.userId)))[0]!.terminatedAt !== null
    }
    await db.update(mcpSignIns).set({ createdAt: new Date(Date.now() - 3_600_000) }).where(eq(mcpSignIns.id, w.signInId))
    expect(await ended()).toBe(false)
    await db.execute(sql`DELETE FROM oauth2_access_tokens WHERE client_id = ${w.clientId}`)
    // Between a refresh's two writes only the rotated token is there.
    const rotated = `rt-${id8()}`
    await db.execute(sql`
      INSERT INTO oauth2_refresh_tokens (id, token, client_id, authorization_code_id, user_id, scopes, expires_at, created_at, revoked, rotation_replay_expires_at)
      VALUES (${rotated}, ${rotated}, ${w.clientId}, ${w.clientId}, ${w.userId}, ARRAY['openid'], (now() AT TIME ZONE 'UTC') + interval '1 day', now(), now(), (now() AT TIME ZONE 'UTC') + interval '20 seconds')
    `)
    expect(await ended()).toBe(false)
    await db.execute(sql`UPDATE oauth2_refresh_tokens SET rotation_replay_expires_at = NULL WHERE id = ${rotated}`)
    expect(await ended()).toBe(true)
  })

  it(`the member's own key subscribes beside a connection that kept its earlier id`, async () => {
    const w = await world()
    const path = `/hooks/own-${id8()}`
    await subscribe(w, path)
    const url = `${base}${path}`
    // As an updated server has it: the id from the member alone, the sign-in known or not.
    await db.update(eventWebhookSubscriptions).set({ publicId: `sub_earlier`, verifiedAt: null }).where(eq(eventWebhookSubscriptions.clientId, w.clientId))
    expect((await subscribe(w, path)).result!.id).toBe(`sub_earlier`)
    expect(at(path).filter((r) => r.json.type === `verification`).at(-1)!.headers[`x-mcp-subscription-id`]).toBe(`sub_earlier`)
    for (const signInId of [w.signInId, null]) {
      await db.update(eventWebhookSubscriptions).set({ signInId, publicId: webhookSubscriptionId(w.userId, url, `issue.updated`, {}) }).where(eq(eventWebhookSubscriptions.clientId, w.clientId))
      const own = await subscribeWebhook({ userId: w.userId, clientId: null, signInId: null, access: FULL_ACCESS }, { name: `issue.updated`, delivery: { mode: `webhook`, url, secret: SECRET } })
      expect(own.id).toBe(webhookSubscriptionId(`${w.userId}|member`, url, `issue.updated`, {}))
      await unsubscribeWebhook({ userId: w.userId, clientId: null, signInId: null }, { name: `issue.updated`, delivery: { url } })
    }
    expect(await db.select().from(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.userId, w.userId))).toHaveLength(1)
  })

  it(`keeps what the member's own sign-in was made with, and nothing once that sign-in is gone`, async () => {
    const w = await world()
    const signInId = `s-${id8()}`
    await db.execute(sql`INSERT INTO auth_sessions (id, token, user_id, signed_in_with, expires_at, created_at, updated_at) VALUES (${signInId}, ${signInId}, ${w.userId}, 'passkey:one', now() + interval '1 day', now(), now())`)
    const rows = () => db.select().from(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.userId, w.userId))
    const own = (path: string) =>
      subscribeWebhook(
        { userId: w.userId, clientId: null, signInId: null, access: FULL_ACCESS, credentialId: signInId },
        { name: `issue.updated`, delivery: { mode: `webhook`, url: `${base.replace(`127.0.0.1`, `localhost`)}${path}`, secret: SECRET } }
      )
    await own(`/hooks/way-${id8()}`)
    expect((await rows()).map((row) => row.signedInWith)).toEqual([`passkey:one`])
    await db.execute(sql`DELETE FROM auth_sessions WHERE id = ${signInId}`)
    await expect(own(`/hooks/way-${id8()}`)).rejects.toThrow(`has ended`)
    expect(await rows()).toHaveLength(1)
  })

  it(`refuses a malformed secret, a non-https url, a non-webhook mode with InvalidParams`, async () => {
    const w = await world()
    const badSecret = await subscribe(w, `/hooks/x`, { delivery: { mode: `webhook`, url: `${base}/hooks/x`, secret: `whsec_short` } })
    expect(badSecret.error!.code).toBe(EVENTS_ERRORS.invalidParams)
    const plain = await subscribe(w, `/hooks/x`, { delivery: { mode: `webhook`, url: `http://127.0.0.1:1/hooks/x`, secret: SECRET } })
    expect(plain.error!.code).toBe(EVENTS_ERRORS.invalidParams)
    const mode = await subscribe(w, `/hooks/x`, { delivery: { mode: `poll`, url: `${base}/hooks/x`, secret: SECRET } })
    expect(mode.error!.code).toBe(EVENTS_ERRORS.invalidParams)
    const rows = await db.select().from(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.userId, w.userId))
    expect(rows).toHaveLength(0)
  })

  it(`a failed verification answers CallbackEndpointError with its category and stores nothing`, async () => {
    const w = await world()
    const bad = await subscribe(w, `/hooks/badchallenge-${id8()}`)
    expect(bad.error).toMatchObject({ code: EVENTS_ERRORS.callbackEndpointError, data: { reason: `challenge_failed` } })
    const closed = await subscribe(w, `/x`, { delivery: { mode: `webhook`, url: `https://127.0.0.1:1/hooks/none`, secret: SECRET } })
    expect(closed.error).toMatchObject({ code: EVENTS_ERRORS.callbackEndpointError, data: { reason: `connection_refused` } })
    const rows = await db.select().from(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.userId, w.userId))
    expect(rows).toHaveLength(0)
  })

  it(`delivers a matching event, Standard Webhooks signed, with the watermark cursor`, async () => {
    const w = await world()
    const path = `/hooks/deliver-${id8()}`
    const sub = await subscribe(w, path, { arguments: { boardId: w.boardId } })
    expect(sub.error).toBeUndefined()
    const row = await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: w.boardId, fields: [`priority`] })
    await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: crypto.randomUUID(), fields: [`title`] })
    await enqueueFor(w.userId)
    await deliverDueWebhooks()
    const events = at(path).filter((r) => !r.json.type)
    expect(events).toHaveLength(1)
    const delivery = events[0]!
    expect(delivery.json).toMatchObject({ eventId: row.id, name: `issue.updated`, data: { fields: [`priority`] } })
    expect(typeof delivery.json.timestamp).toBe(`string`)
    expect(typeof delivery.json.cursor).toBe(`string`)
    expect(delivery.headers[`content-type`]).toBe(`application/json`)
    expect(delivery.headers[`x-mcp-subscription-id`]).toBe(sub.result!.id)
    expect(delivery.headers[`webhook-id`]).toMatch(/^msg_[A-Za-z0-9_-]+$/)
    expect(Math.abs(Number(delivery.headers[`webhook-timestamp`]) - Date.now() / 1000)).toBeLessThan(60)
    expect(signed(SECRET, delivery)).toBe(true)
    expect(await deliveriesOf(w.userId)).toEqual([{ status: `delivered`, attempts: 1, kind: `event`, lastError: null }])
    // The refresh carries the advanced watermark and a healthy status.
    const refresh = await subscribe(w, path, { arguments: { boardId: w.boardId }, cursor: sub.result!.cursor })
    expect(refresh.result!.cursor).not.toBe(sub.result!.cursor)
    expect(refresh.result!.deliveryStatus).toMatchObject({ active: true, lastError: null })
    expect(typeof refresh.result!.deliveryStatus.lastDeliveryAt).toBe(`string`)
  })

  it(`retries a 503 on the schedule (same webhook-id, fresh signature) and gives up on 410`, async () => {
    const w = await world()
    const path = `/hooks/gone-${id8()}`
    script.set(path, [503, 410])
    await subscribe(w, path)
    await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: w.boardId, fields: [`title`] })
    await enqueueFor(w.userId)
    await deliverDueWebhooks()
    expect(await deliveriesOf(w.userId)).toEqual([{ status: `pending`, attempts: 1, kind: `event`, lastError: `http_5xx` }])
    await deliverDueWebhooks() // not due yet (30 s)
    expect(at(path).filter((r) => r.json.eventId)).toHaveLength(1)
    await deliverDueWebhooks(new Date(Date.now() + 31_000))
    const tries = at(path).filter((r) => r.json.eventId)
    expect(tries).toHaveLength(2)
    expect(tries[1]!.headers[`webhook-id`]).toBe(tries[0]!.headers[`webhook-id`])
    expect(signed(SECRET, tries[1]!)).toBe(true)
    expect(await deliveriesOf(w.userId)).toEqual([{ status: `abandoned`, attempts: 2, kind: `event`, lastError: `http_4xx` }])
    const status = await subscribe(w, path)
    expect(status.result!.deliveryStatus).toMatchObject({ active: true, lastError: `http_4xx` })
  })

  it(`a lost team ends the subscription with a signed terminated envelope`, async () => {
    const w = await world()
    const path = `/hooks/revoked-${id8()}`
    const sub = await subscribe(w, path, { arguments: { teamId: w.teamId } })
    expect(sub.error).toBeUndefined()
    await db.delete(teamMembers).where(and(eq(teamMembers.teamId, w.teamId), eq(teamMembers.userId, w.userId)))
    invalidateMembershipCaches()
    await emit(w.teamId, `issue.updated`, { issueId: crypto.randomUUID(), boardId: w.boardId, fields: [`title`] })
    await enqueueFor(w.userId)
    await deliverDueWebhooks()
    const bodies = at(path).filter((r) => r.json.type !== `verification`)
    expect(bodies.map((r) => r.json)).toEqual([
      { type: `terminated`, error: { code: EVENTS_ERRORS.forbidden, message: `Forbidden`, data: { reason: `Access revoked` } } },
    ])
    expect(bodies[0]!.headers[`webhook-id`]).toMatch(/^msg_terminated_/)
    expect(signed(SECRET, bodies[0]!)).toBe(true)
    const rows = await db.select().from(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.userId, w.userId))
    expect(rows).toHaveLength(0)
  })

  it(`events/unsubscribe deletes by key and answers an empty result, also when unknown`, async () => {
    const w = await world()
    const path = `/hooks/bye-${id8()}`
    await subscribe(w, path)
    const bye = await rpc(w.token, `events/unsubscribe`, { name: `issue.updated`, arguments: {}, delivery: { url: `${base}${path}` } })
    expect(bye.error).toBeUndefined()
    expect(Object.keys(bye.result!).filter((k) => k !== `resultType` && k !== `_meta`)).toEqual([])
    const rows = await db.select().from(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.userId, w.userId))
    expect(rows).toHaveLength(0)
    const unknown = await rpc(w.token, `events/unsubscribe`, { name: `issue.updated`, arguments: {}, delivery: { url: `${base}${path}` } })
    expect(unknown.error).toBeUndefined()
  })
})

/** Reads SSE frames off a stream until `until` holds; throws with what it
 *  saw after 45 s. #EXP-2701: ONE read is in flight per reader across calls
 *  (a timed-out `read()` raced and dropped used to swallow the next chunk,
 *  the very frame the test waited for), and a partial frame carries over. */
const readerState = new WeakMap<ReadableStreamDefaultReader<Uint8Array>, { buffer: string; pending: ReturnType<ReadableStreamDefaultReader<Uint8Array>[`read`]> | null; decoder: TextDecoder }>()
async function frames(reader: ReadableStreamDefaultReader<Uint8Array>, until: (all: any[]) => boolean): Promise<any[]> {
  let state = readerState.get(reader)
  if (!state) readerState.set(reader, (state = { buffer: ``, pending: null, decoder: new TextDecoder() }))
  const all: any[] = []
  const deadline = Date.now() + 45_000
  while (!until(all)) {
    if (Date.now() > deadline) throw new Error(`no matching SSE frame within 45 s; saw ${JSON.stringify(all.map((f) => f.method ?? Object.keys(f)))}`)
    state.pending ??= reader.read()
    const chunk = await Promise.race([state.pending, new Promise<null>((resolve) => setTimeout(() => resolve(null), 200))])
    if (!chunk) continue
    state.pending = null
    if (chunk.done) break
    state.buffer += state.decoder.decode(chunk.value, { stream: true })
    let at: number
    while ((at = state.buffer.indexOf(`\n\n`)) >= 0) {
      const frame = state.buffer.slice(0, at)
      state.buffer = state.buffer.slice(at + 2)
      const data = frame.split(`\n`).find((line) => line.startsWith(`data: `))
      if (data) all.push(JSON.parse(data.slice(6)))
    }
  }
  return all
}

describe.skipIf(!ready.ok)(`subscriptions/listen on /api/mcp (real db, #EXP-2679)`, () => {
  it(`acknowledges the agreed subset first, then events/list_changed, then completes`, async () => {
    const w = await world()
    const abort = new AbortController()
    const response = await post({
      request: request(w.token, `subscriptions/listen`, { notifications: { eventsListChanged: true, toolsListChanged: true, resourcesListChanged: true } }, 41, abort.signal),
    })
    expect(response.headers.get(`content-type`)).toContain(`text/event-stream`)
    const reader = response.body!.getReader()
    const opened = await frames(reader, (all) => all.length >= 1)
    expect(opened[0]).toEqual({
      jsonrpc: `2.0`,
      method: `notifications/subscriptions/acknowledged`,
      params: { _meta: { [SUBSCRIPTION_ID_META]: 41 }, notifications: { eventsListChanged: true } },
    })
    abort.abort()
    await reader.cancel().catch(() => {})

    // The same sources, polled fast: a new name in the team's stream changes the list.
    const caller = { user: { id: w.userId }, sessionId: null, access: { full: false, fullTeamIds: new Set([w.teamId]), grantedBoardIds: new Set(), visibleTeamIds: new Set([w.teamId]) } }
    const sources = (await exponentialToolProvider.listen!(caller as never, new Request(`http://localhost/api/mcp`))) as never
    const live = await serveSubscriptionsListen({ id: `s-1`, params: { notifications: { eventsListChanged: true } } }, sources, { pollMs: 100, lifetimeMs: 2_500 })
    const liveReader = live.body!.getReader()
    const acked = await frames(liveReader, (all) => all.length >= 1)
    expect(acked[0].method).toBe(`notifications/subscriptions/acknowledged`)
    await emit(w.teamId, `deploy.finished.${id8()}`, {})
    const rest = await frames(liveReader, (all) => all.some((f) => f.result))
    expect(rest[0]).toEqual({ jsonrpc: `2.0`, method: `notifications/events/list_changed`, params: { _meta: { [SUBSCRIPTION_ID_META]: `s-1` } } })
    expect(rest[rest.length - 1]).toEqual({ jsonrpc: `2.0`, id: `s-1`, result: { resultType: `complete`, _meta: { [SUBSCRIPTION_ID_META]: `s-1` } } })
    expect(rest.filter((f) => f.method && f.method !== `notifications/events/list_changed`)).toEqual([])
  })
})
