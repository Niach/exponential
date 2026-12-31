// #EXP-2679 (event core P3, @exp/emcp fixtures/events.json `webhook`): the
// SEP-3415 webhook delivery of `io.modelcontextprotocol/events`
// (§Webhook-Based Delivery) on /api/mcp:
// - `events/subscribe` (§Subscribing, §Subscription TTL, §Subscription
//   identity) upserts one durable row per (principal, url, name, arguments),
//   after the endpoint proved intent (§Webhook security, option 1: the
//   verification handshake, cached per (principal, url));
// - `events/unsubscribe` (§Unsubscribing) deletes it by key;
// - the ENQUEUE pass reads each subscription's rows from its position to
//   the visibility horizon (lib/events-feed.ts: commit-order safe) into the
//   durable outbox (`event_webhook_deliveries`), and ends a subscription
//   whose team is no longer readable with a `terminated` envelope
//   (§Subscription Termination); a retention gap posts a `gap` envelope
//   (§Cursor Lifecycle);
// - the DELIVERY pass POSTs due messages, Standard Webhooks signed (both
//   secrets during a rotation's grace), retrying each independently
//   (§Webhook event delivery: bounded, 410/413 not retried) and suspending
//   on a sustained failure rate until the next refresh;
// - the SWEEP drops expired subscriptions and old outbox rows.
// Every pass is multi-replica safe (FOR UPDATE SKIP LOCKED, leased claims).
//
// SSRF (§Webhook security): on the cloud (CLOUD_INSTANCE=true) the url must
// resolve to public addresses only, checked at subscribe AND right before
// every POST (verification included), and no POST follows a redirect. Bun's
// fetch cannot be pinned to the vetted address, so a DNS-rebind race of a
// few milliseconds between the check and the connect stays the residual (the
// same accepted one as lib/emcp/upstream/net.ts). A self-host may target its
// LAN (a local receiver is a legitimate target there), like net.ts.
import { randomBytes, randomUUID, timingSafeEqual } from "node:crypto"
import { and, asc, eq, gt, gte, inArray, isNotNull, isNull, lt, lte, ne, or, sql } from "drizzle-orm"
import { contract } from "@exp/domain-contract"
import {
  canonicalJson,
  classifyDelivery,
  encodeEventCursor,
  EVENTS_ERRORS,
  eventOccurrence,
  grantTtl,
  nextAttemptDelayMs,
  parseEventFilter,
  parseWebhookSecret,
  positionAfter,
  recordDeliveryAttempt,
  signWebhook,
  WEBHOOK_LIMITS,
  webhookMessageId,
  webhookSubscriptionId,
  webhookWatermark,
  type EventFilter,
  type EventPosition,
  type WebhookErrorCategory,
} from "@exp/emcp/events"
import { db } from "@/db/connection"
import { events, eventWebhookDeliveries, eventWebhookSubscriptions, mcpSignIns, type EventWebhookSubscription } from "@/db/schema"
import { getUserTeamIds } from "@/lib/auth/membership"
import { eventWebhookSecretSlot, openSecret, sealSecret } from "@/lib/emcp/vault"
import { resolveMcpAccessForGrant, type McpAccess } from "@/lib/emcp/scope"
import { isPublicAddress, resolvesToPublicAddresses } from "@/lib/import/public-address"
import { EVENTS_SEQ_CHANNEL } from "@/lib/events"
import {
  assertEventNames,
  enableWebhookDelivery,
  eventHorizon,
  eventPosition,
  EventFeedError,
  eventReach,
  filterTeams,
  readableTeamIds,
  readSubscriptionBetween,
  resolveStart,
} from "@/lib/events-feed"
import { signInIsLive } from "@/lib/emcp/sign-ins"
import { endedSince } from "@/lib/auth/access-ends"
import { signInStandsNow, wayOfSignIn } from "@/lib/auth/signed-in-with"
import { listenChannel } from "@/lib/pg-listen"

type Tx = Parameters<Parameters<typeof db.transaction>[0]>[0]

const cloud = () => (process.env.CLOUD_INSTANCE ?? ``).toLowerCase() === `true`
const DAY_MS = 24 * 60 * 60 * 1000
const retentionCutoff = (now: Date) => new Date(now.getTime() - contract.events.retentionDays * DAY_MS)
const random = () => randomBytes(18).toString(`base64url`)
const invalid = (message: string) => new EventFeedError(`invalidParams`, message)
const callbackError = (reason: WebhookErrorCategory) =>
  new EventFeedError(`callbackEndpointError`, `Callback endpoint error`, { reason })

/** Who subscribes: the member (the principal) and the OAuth client, whose
 *  grant the enqueue pass keeps rechecking. */
export interface WebhookCaller {
  userId: string
  clientId: string | null
  /** The OAuth sign-in it subscribes through; null = the member's own credential. */
  signInId: string | null
  access: McpAccess
  /** When the request came (unix ms). */
  since?: number
  /** The member's own session or key. */
  credentialId?: string | null
}

/** The teams a credential reads now: the member's, narrowed by its grant. */
export { readableTeamIds }

// ── params ───────────────────────────────────────────────────────────

interface WebhookKeyParams {
  name: string
  filter: EventFilter
  url: string
}

function parseKey(params: Record<string, unknown>): WebhookKeyParams & { delivery: Record<string, unknown> } {
  const name = params.name
  if (typeof name !== `string` || !name || name.length > 128) throw invalid(`name must be an event name`)
  const filter = parseEventFilter(params.arguments)
  if (typeof filter === `string`) throw invalid(filter)
  const delivery = params.delivery
  if (!delivery || typeof delivery !== `object` || Array.isArray(delivery)) throw invalid(`delivery must be an object`)
  const d = delivery as Record<string, unknown>
  return { name, filter, url: webhookUrl(d.url), delivery: d }
}

/** §Webhook security "TLS requirement": an absolute https URL (normalized:
 *  the key compares this form), no credentials in it. */
function webhookUrl(raw: unknown): string {
  if (typeof raw !== `string` || raw.length > 2048) throw invalid(`delivery.url must be an https URL`)
  let url: URL
  try {
    url = new URL(raw)
  } catch {
    throw invalid(`delivery.url must be an https URL`)
  }
  if (url.protocol !== `https:`) throw invalid(`delivery.url must be an https URL`)
  if (url.username || url.password) throw invalid(`delivery.url must not carry credentials`)
  url.hash = ``
  return url.href
}

/** Whether the server may POST to `url` now (§Webhook security "SSRF
 *  prevention"; the cloud only, see the header). */
export async function webhookUrlAllowed(url: string): Promise<boolean> {
  if (!cloud()) return true
  const host = new URL(url).hostname.replace(/^\[|\]$/g, ``)
  const literal = /^[\d.]+$/.test(host) || host.includes(`:`)
  return literal ? isPublicAddress(host) : await resolvesToPublicAddresses(host).catch(() => false)
}

// ── the POST ─────────────────────────────────────────────────────────

/** A transport failure as a §Webhook delivery status category (never the
 *  endpoint's own words: no response oracle). */
export function networkErrorCategory(error: unknown): WebhookErrorCategory {
  const e = error as { name?: string; code?: string; message?: string; cause?: { name?: string; code?: string; message?: string } }
  if (e?.name === `TimeoutError` || e?.name === `AbortError`) return `timeout`
  const text = [e?.code, e?.message, e?.cause?.name, e?.cause?.code, e?.cause?.message].filter(Boolean).join(` `)
  if (/redirect/i.test(text)) return `http_4xx`
  if (/CERT|TLS|SSL|SELF_SIGNED|ALTNAME|UNABLE_TO_VERIFY|handshake/i.test(text)) return `tls_error`
  if (/timeout|timed out|ETIMEDOUT/i.test(text)) return `timeout`
  return `connection_refused`
}

/** One signed POST (§Webhook security "Signature scheme" + the delivery
 *  profile): a fresh timestamp and signature per attempt, never a redirect. */
async function postWebhook(
  target: { url: string; publicId: string },
  secrets: readonly string[],
  webhookId: string,
  body: string,
  timeoutMs: number
): Promise<{ response: Response } | { error: WebhookErrorCategory }> {
  if (!(await webhookUrlAllowed(target.url))) return { error: `connection_refused` }
  const timestamp = Math.floor(Date.now() / 1000)
  try {
    const response = await fetch(target.url, {
      method: `POST`,
      redirect: `error`,
      signal: AbortSignal.timeout(timeoutMs),
      headers: {
        "content-type": `application/json`,
        "webhook-id": webhookId,
        "webhook-timestamp": String(timestamp),
        "webhook-signature": signWebhook(secrets, webhookId, timestamp, body),
        "x-mcp-subscription-id": target.publicId,
      },
      body,
    })
    return { response }
  } catch (error) {
    return { error: networkErrorCategory(error) }
  }
}

async function readLimited(response: Response, max: number): Promise<string> {
  const reader = response.body?.getReader()
  if (!reader) return ``
  const chunks: Uint8Array[] = []
  let size = 0
  for (;;) {
    const { done, value } = await reader.read()
    if (done) break
    size += value.length
    if (size > max) {
      await reader.cancel().catch(() => {})
      return ``
    }
    chunks.push(value)
  }
  return Buffer.concat(chunks).toString(`utf8`)
}

// §Webhook security: verification POSTs are rate-limited per destination host.
const VERIFY_PER_HOST_PER_MINUTE = 10
const verifyLog = new Map<string, number[]>()

function takeVerifySlot(url: string, nowMs: number): boolean {
  const host = new URL(url).host
  const recent = (verifyLog.get(host) ?? []).filter((at) => nowMs - at < 60_000)
  if (recent.length >= VERIFY_PER_HOST_PER_MINUTE) return false
  recent.push(nowMs)
  verifyLog.set(host, recent)
  return true
}

/** §Webhook security "Endpoint verification" option 1: a signed
 *  `{type: "verification", challenge}`; the endpoint echoes `{challenge}` in
 *  a 2xx body, compared in constant time. Throws CallbackEndpointError. */
export async function verifyWebhookEndpoint(url: string, publicId: string, secret: string): Promise<void> {
  if (!takeVerifySlot(url, Date.now())) {
    throw new EventFeedError(`resourceExhausted`, `Too many endpoint verifications for this host`, {
      limit: `verifications`,
      max: VERIFY_PER_HOST_PER_MINUTE,
    })
  }
  const challenge = random()
  const body = JSON.stringify({ type: `verification`, challenge })
  const sent = await postWebhook({ url, publicId }, [secret], webhookMessageId(`verification`, random()), body, WEBHOOK_LIMITS.verificationTimeoutMs)
  if (`error` in sent) throw callbackError(sent.error === `http_4xx` || sent.error === `http_5xx` ? `challenge_failed` : sent.error)
  const { response } = sent
  if (response.status < 200 || response.status >= 300) {
    await response.body?.cancel().catch(() => {})
    throw callbackError(`challenge_failed`)
  }
  let echoed: unknown
  try {
    echoed = (JSON.parse(await readLimited(response, 4096)) as { challenge?: unknown })?.challenge
  } catch {
    echoed = null
  }
  const want = Buffer.from(challenge)
  const got = Buffer.from(typeof echoed === `string` ? echoed : ``)
  if (got.length !== want.length || !timingSafeEqual(got, want)) throw callbackError(`challenge_failed`)
}

// ── events/subscribe + events/unsubscribe ────────────────────────────

export interface WebhookSubscribeResult {
  resultType: `complete`
  id: string
  refreshBefore: string | null
  cursor: string
  truncated: boolean
  deliveryStatus?: {
    active: boolean
    lastDeliveryAt: string | null
    lastError: WebhookErrorCategory | null
    failedSince?: string
  }
}

type Subscriber = Pick<WebhookCaller, `userId` | `clientId` | `signInId`>

/** §Subscription identity: the principal is the connection, so two sign-ins
 *  of one member never refresh or end each other's subscriptions. */
const keyWhere = (caller: Subscriber, key: WebhookKeyParams) =>
  and(
    eq(eventWebhookSubscriptions.userId, caller.userId),
    caller.signInId ? eq(eventWebhookSubscriptions.signInId, caller.signInId) : isNull(eventWebhookSubscriptions.signInId),
    caller.clientId ? eq(eventWebhookSubscriptions.clientId, caller.clientId) : isNull(eventWebhookSubscriptions.clientId),
    eq(eventWebhookSubscriptions.url, key.url),
    eq(eventWebhookSubscriptions.name, key.name),
    eq(eventWebhookSubscriptions.argumentsKey, canonicalJson(key.filter))
  )!

const positionOfSub = (sub: Pick<EventWebhookSubscription, `positionTxId` | `positionSeq`>): EventPosition => ({
  txId: String(sub.positionTxId),
  seq: Number(sub.positionSeq),
})

/** The first position at or after `since` among `teamIds`' rows below the
 *  horizon, as the exclusive position just before it (else the horizon). */
async function positionSince(since: Date, teamIds: readonly string[], horizon: EventPosition): Promise<EventPosition> {
  if (teamIds.length === 0) return horizon
  const [row] = await db
    .select({ txId: events.txId, seq: events.seq })
    .from(events)
    .where(and(inArray(events.teamId, [...teamIds]), gte(events.createdAt, since), sql`${events.txId} < ${horizon.txId}::xid8`))
    .orderBy(events.txId, events.seq)
    .limit(1)
  return row ? { txId: String(row.txId), seq: Math.max(0, Number(row.seq) - 1) } : horizon
}

/** §Webhook event delivery: the safe-to-persist watermark of a subscription. */
async function watermarkOf(sub: Pick<EventWebhookSubscription, `id` | `positionTxId` | `positionSeq`>, database: typeof db | Tx = db): Promise<EventPosition> {
  const [oldest] = await database
    .select({ txId: eventWebhookDeliveries.txId, seq: eventWebhookDeliveries.seq })
    .from(eventWebhookDeliveries)
    .where(
      and(
        eq(eventWebhookDeliveries.subscriptionId, sub.id),
        eq(eventWebhookDeliveries.status, `pending`),
        eq(eventWebhookDeliveries.kind, `event`)
      )
    )
    .orderBy(eventWebhookDeliveries.txId, eventWebhookDeliveries.seq)
    .limit(1)
  return webhookWatermark(positionOfSub(sub), oldest?.txId ? { txId: String(oldest.txId), seq: Number(oldest.seq) } : null)
}

function parseTtl(params: Record<string, unknown>): number | null | undefined {
  if (!(`ttlMs` in params) || params.ttlMs === undefined) return undefined
  if (params.ttlMs === null) return null
  if (typeof params.ttlMs !== `number` || !Number.isFinite(params.ttlMs)) throw invalid(`ttlMs must be a number or null`)
  return params.ttlMs
}

function parseCursor(params: Record<string, unknown>): { cursor: string | null; maxAgeMs?: number } {
  const cursor = params.cursor
  if (cursor !== undefined && cursor !== null && typeof cursor !== `string`) throw invalid(`cursor must be a string or null`)
  const maxAge = params.maxAgeMs
  if (maxAge !== undefined && maxAge !== null && (typeof maxAge !== `number` || !Number.isFinite(maxAge) || maxAge < 0)) {
    throw invalid(`maxAgeMs must be a non-negative number`)
  }
  return { cursor: (cursor as string | null | undefined) ?? null, ...(typeof maxAge === `number` ? { maxAgeMs: maxAge } : {}) }
}

/** SEP-3415 §Subscribing: `events/subscribe` (idempotent by key). */
export async function subscribeWebhook(
  caller: WebhookCaller,
  params: Record<string, unknown>,
  opts: { now?: Date; retried?: boolean } = {}
): Promise<WebhookSubscribeResult> {
  const startedAt = caller.since ?? Date.now()
  const now = opts.now ?? new Date()
  const key = parseKey(params)
  if (key.delivery.mode !== `webhook`) throw invalid(`delivery.mode must be "webhook"`)
  const secretKey = parseWebhookSecret(key.delivery.secret)
  if (typeof secretKey === `string`) throw invalid(secretKey)
  const secret = key.delivery.secret as string
  const ttlMs = parseTtl(params)
  const { cursor, maxAgeMs } = parseCursor(params)
  const teamIds = filterTeams(key.filter, await readableTeamIds(caller.userId, caller.access, key.filter))
  await assertEventNames([key.name], teamIds)
  if (!(await webhookUrlAllowed(key.url))) throw invalid(`delivery.url is not a public address`)

  const publicId = webhookSubscriptionId(`${caller.userId}|${caller.signInId ?? `member`}`, key.url, key.name, key.filter)
  let existing: EventWebhookSubscription | undefined = (await db.select().from(eventWebhookSubscriptions).where(keyWhere(caller, key)).limit(1))[0]
  // A lapsed or terminated row is gone: this is a fresh subscribe (§Subscribing).
  if (existing && (existing.terminatedAt || (existing.expiresAt && existing.expiresAt <= now))) {
    await db.delete(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.id, existing.id))
    existing = undefined
  }

  // §Webhook security: verification is cached per (principal, url).
  const [verified] = await db
    .select({ at: eventWebhookSubscriptions.verifiedAt })
    .from(eventWebhookSubscriptions)
    .where(
      and(
        eq(eventWebhookSubscriptions.userId, caller.userId),
        eq(eventWebhookSubscriptions.url, key.url),
        gt(eventWebhookSubscriptions.verifiedAt, new Date(now.getTime() - WEBHOOK_LIMITS.verificationCacheMs))
      )
    )
    .orderBy(sql`${eventWebhookSubscriptions.verifiedAt} DESC`)
    .limit(1)
  let verifiedAt = verified?.at ?? null
  if (!verifiedAt) {
    await verifyWebhookEndpoint(key.url, existing?.publicId ?? publicId, secret)
    verifiedAt = now
  }

  const expiresAt = grantTtl(ttlMs, now.getTime())
  const refreshBefore = expiresAt === null ? null : new Date(expiresAt).toISOString()

  if (existing) {
    const sub = existing
    const current = openSecret(sub.secretCiphertext, eventWebhookSecretSlot(sub.id))
    const rotated = current !== secret
    let position = positionOfSub(sub)
    // §Subscribing `cursor`: at or behind the in-flight position = no-op.
    const decoded = cursor ? (await resolveStart(cursor, undefined, now)).start : null
    const moved = decoded && positionAfter(decoded, position) ? decoded : null
    if (moved) position = moved
    await db.transaction(async (tx) => {
      await tx
        .update(eventWebhookSubscriptions)
        .set({
          ...(rotated
            ? {
                secretCiphertext: sealSecret(secret, eventWebhookSecretSlot(sub.id)),
                previousSecretCiphertext: current === null ? null : sealSecret(current, eventWebhookSecretSlot(sub.id, true)),
                previousSecretUntil: current === null ? null : new Date(now.getTime() + WEBHOOK_LIMITS.secretGraceMs),
              }
            : {}),
          ...(moved ? { positionTxId: moved.txId, positionSeq: moved.seq, positionAt: now } : {}),
          expiresAt: expiresAt === null ? null : new Date(expiresAt),
          verifiedAt,
          // §Subscription identity `active`: a refresh reactivates delivery.
          active: true,
          ...(sub.active ? {} : { windowStartedAt: null, windowAttempts: 0, windowFailures: 0 }),
          updatedAt: now,
        })
        .where(eq(eventWebhookSubscriptions.id, sub.id))
      if (!sub.active) {
        await tx
          .update(eventWebhookDeliveries)
          .set({ nextAttemptAt: now })
          .where(and(eq(eventWebhookDeliveries.subscriptionId, sub.id), eq(eventWebhookDeliveries.status, `pending`)))
      }
      if (moved) {
        // Pending events at or before the client's own cursor are acknowledged.
        await tx
          .update(eventWebhookDeliveries)
          .set({ status: `abandoned` })
          .where(
            and(
              eq(eventWebhookDeliveries.subscriptionId, sub.id),
              eq(eventWebhookDeliveries.status, `pending`),
              eq(eventWebhookDeliveries.kind, `event`),
              sql`(${eventWebhookDeliveries.txId}, ${eventWebhookDeliveries.seq}) <= (${moved.txId}::xid8, ${moved.seq})`
            )
          )
      }
    })
    const watermark = await watermarkOf({ id: sub.id, positionTxId: position.txId, positionSeq: position.seq })
    return {
      resultType: `complete`,
      id: sub.publicId,
      refreshBefore,
      cursor: encodeEventCursor(watermark, now.getTime()),
      truncated: false,
      // §Webhook delivery status: `active` as it was (false = this refresh reactivated it).
      deliveryStatus: {
        active: sub.active,
        lastDeliveryAt: sub.lastDeliveryAt?.toISOString() ?? null,
        lastError: (sub.lastError as WebhookErrorCategory | null) ?? null,
        ...(sub.failedSince ? { failedSince: sub.failedSince.toISOString() } : {}),
      },
    }
  }

  // §Cursor Lifecycle: null = from now; a cursor replays; maxAgeMs bounds it.
  const horizon = await eventHorizon()
  const start = await resolveStart(cursor, maxAgeMs, now, horizon)
  const position = start.start ?? (start.since ? await positionSince(start.since, teamIds, horizon) : horizon)
  const id = randomUUID()
  const signedInWith = caller.credentialId ? await wayOfSignIn(db, caller.credentialId) : null
  const inserted = await db
    .insert(eventWebhookSubscriptions)
    .values({
      id,
      publicId,
      userId: caller.userId,
      clientId: caller.clientId,
      signInId: caller.signInId,
      signedInWith,
      name: key.name,
      arguments: key.filter as Record<string, string>,
      argumentsKey: canonicalJson(key.filter),
      url: key.url,
      teamIds,
      secretCiphertext: sealSecret(secret, eventWebhookSecretSlot(id)),
      positionTxId: position.txId,
      positionSeq: position.seq,
      positionAt: now,
      expiresAt: expiresAt === null ? null : new Date(expiresAt),
      verifiedAt,
      createdAt: now,
      updatedAt: now,
    })
    .onConflictDoNothing()
    .returning({ id: eventWebhookSubscriptions.id })
  // The receiver was asked in between: the member's access may have ended.
  const gone = caller.credentialId ? !(await signInStandsNow(db, caller.userId, caller.credentialId)) : false
  if (gone || (await endedSince(db, caller.userId, startedAt))) {
    await db.delete(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.id, id))
    throw invalid(`the credential that subscribes has ended`)
  }
  if (inserted.length === 0) {
    // A concurrent subscribe with the same key won: refresh it instead.
    if (opts.retried) throw invalid(`subscription is being created concurrently`)
    return subscribeWebhook(caller, params, { ...opts, retried: true })
  }
  return {
    resultType: `complete`,
    id: publicId,
    refreshBefore,
    cursor: encodeEventCursor(position, now.getTime()),
    truncated: start.truncated,
  }
}

/** SEP-3415 §Unsubscribing: delete by key; the empty Result either way. */
export async function unsubscribeWebhook(caller: Subscriber, params: Record<string, unknown>): Promise<Record<string, never>> {
  const key = parseKey(params)
  await db.delete(eventWebhookSubscriptions).where(keyWhere(caller, key))
  return {}
}

// ── the enqueue pass ─────────────────────────────────────────────────

const PAGE = 500

/** The teams a subscription's principal reads now, through the
 *  sign-in that subscribed (one that is revoked or ran out reads nothing:
 *  no list shows it, so nobody could end what it still receives). */
async function currentReach(sub: EventWebhookSubscription): Promise<string[]> {
  const mine = await getUserTeamIds(sub.userId)
  if (!sub.clientId) return mine
  if (!sub.signInId) return []
  const [grant] = await db
    .select({ allTeams: mcpSignIns.allTeams, teamIds: mcpSignIns.teamIds, boardIds: mcpSignIns.boardIds })
    .from(mcpSignIns)
    .where(and(eq(mcpSignIns.id, sub.signInId), eq(mcpSignIns.userId, sub.userId), eq(mcpSignIns.kind, `builtin`), signInIsLive(db)))
    .limit(1)
  if (!grant) return []
  return eventReach(mine, await resolveMcpAccessForGrant(grant), sub.arguments as EventFilter)
}

const ACCESS_REVOKED = { code: EVENTS_ERRORS.forbidden, message: `Forbidden`, data: { reason: `Access revoked` } }

/** §Subscription Termination (webhook): queue the signed `terminated`
 *  envelope; nothing else is sent, the row goes once it is. */
async function terminate(tx: Tx, sub: EventWebhookSubscription, error: { code: number; message: string; data?: Record<string, unknown> }, now: Date) {
  await tx
    .update(eventWebhookDeliveries)
    .set({ status: `abandoned` })
    .where(and(eq(eventWebhookDeliveries.subscriptionId, sub.id), eq(eventWebhookDeliveries.status, `pending`)))
  await tx.insert(eventWebhookDeliveries).values({
    subscriptionId: sub.id,
    webhookId: webhookMessageId(`terminated`, random()),
    kind: `terminated`,
    payload: { type: `terminated`, error },
    nextAttemptAt: now,
  })
  await tx.update(eventWebhookSubscriptions).set({ terminatedAt: now, updatedAt: now }).where(eq(eventWebhookSubscriptions.id, sub.id))
}

/** A person's access ended: so do their subscriptions, and each receiver is
 *  told with the signed `terminated` envelope. */
export async function terminateWebhooksInTx(tx: Tx, userId: string, now: Date, signedInWith?: string): Promise<void> {
  const rows = await tx
    .select()
    .from(eventWebhookSubscriptions)
    .where(
      and(
        eq(eventWebhookSubscriptions.userId, userId),
        isNull(eventWebhookSubscriptions.terminatedAt),
        signedInWith === undefined ? undefined : eq(eventWebhookSubscriptions.signedInWith, signedInWith)
      )
    )
    .orderBy(eventWebhookSubscriptions.id)
    .for(`update`)
  for (const sub of rows) await terminate(tx, sub, ACCESS_REVOKED, now)
}

async function enqueueOne(id: string, horizon: EventPosition, now: Date): Promise<number> {
  return db.transaction(async (tx) => {
    const [sub] = await tx
      .select()
      .from(eventWebhookSubscriptions)
      .where(and(eq(eventWebhookSubscriptions.id, id), isNull(eventWebhookSubscriptions.terminatedAt)))
      .for(`update`, { skipLocked: true })
    if (!sub) return 0
    const reach = new Set(await currentReach(sub))
    if (sub.teamIds.length === 0 || sub.teamIds.some((teamId) => !reach.has(teamId))) {
      await terminate(tx, sub, ACCESS_REVOKED, now)
      return 1
    }
    const [{ pending }] = (await tx
      .select({ pending: sql<number>`count(*)::int` })
      .from(eventWebhookDeliveries)
      .where(and(eq(eventWebhookDeliveries.subscriptionId, sub.id), eq(eventWebhookDeliveries.status, `pending`)))) as [{ pending: number }]
    let room = WEBHOOK_LIMITS.pendingPerSubscription - pending
    if (room <= 0) return 0
    let position = positionOfSub(sub)
    let queued = 0
    // §Cursor Lifecycle: rows older than the retention are gone: a `gap`.
    if (sub.positionAt < retentionCutoff(now)) {
      position = await positionSince(retentionCutoff(now), sub.teamIds, horizon)
      await tx.insert(eventWebhookDeliveries).values({
        subscriptionId: sub.id,
        webhookId: webhookMessageId(`gap`, random()),
        kind: `gap`,
        payload: { type: `gap` },
        nextAttemptAt: now,
      })
      queued++
      room--
    }
    let capped = false
    while (positionAfter(horizon, position)) {
      const want = Math.min(PAGE, room)
      const rows = await readSubscriptionBetween([sub.name], sub.arguments as EventFilter, sub.teamIds, position, horizon, want)
      if (rows.length) {
        await tx.insert(eventWebhookDeliveries).values(
          rows.map((row) => {
            const at = eventPosition(row)
            return {
              subscriptionId: sub.id,
              webhookId: webhookMessageId(`event`, random()),
              kind: `event`,
              payload: eventOccurrence(row),
              txId: at.txId,
              seq: at.seq,
              nextAttemptAt: now,
            }
          })
        )
        queued += rows.length
        room -= rows.length
        position = eventPosition(rows[rows.length - 1]!)
      }
      if (rows.length < want) break
      if (room <= 0) {
        capped = true
        break
      }
    }
    if (!capped && positionAfter(horizon, position)) position = horizon
    await tx
      .update(eventWebhookSubscriptions)
      .set({ positionTxId: position.txId, positionSeq: position.seq, ...(capped ? {} : { positionAt: now }) })
      .where(eq(eventWebhookSubscriptions.id, sub.id))
    return queued
  })
}

/** Reads every live, verified subscription's new rows into the outbox. */
export async function enqueueWebhookEvents(now: Date = new Date()): Promise<number> {
  const horizon = await eventHorizon()
  const subs = await db
    .select({ id: eventWebhookSubscriptions.id })
    .from(eventWebhookSubscriptions)
    .where(
      and(
        isNull(eventWebhookSubscriptions.terminatedAt),
        isNotNull(eventWebhookSubscriptions.verifiedAt),
        or(isNull(eventWebhookSubscriptions.expiresAt), gt(eventWebhookSubscriptions.expiresAt, now))
      )
    )
  let total = 0
  for (const sub of subs) {
    try {
      total += await enqueueOne(sub.id, horizon, now)
    } catch (err) {
      console.error(`[event-webhooks] enqueue failed`, err)
    }
  }
  return total
}

// ── the delivery pass ────────────────────────────────────────────────

const LEASE_MS = 60_000
const CONCURRENCY = 8

/** POSTs the due outbox rows (claimed with a lease, SKIP LOCKED). */
export async function deliverDueWebhooks(now: Date = new Date(), limit = 50): Promise<number> {
  const claimable = sql`
    SELECT d.id FROM ${eventWebhookDeliveries} d
    JOIN ${eventWebhookSubscriptions} s ON s.id = d.subscription_id
    WHERE d.status = 'pending' AND d.next_attempt_at <= ${now}
      AND s.verified_at IS NOT NULL
      AND (s.expires_at IS NULL OR s.expires_at > ${now})
      AND ((s.active AND s.terminated_at IS NULL) OR d.kind = 'terminated')
    ORDER BY d.next_attempt_at
    LIMIT ${limit}
    FOR UPDATE OF d SKIP LOCKED`
  const claimed = await db
    .update(eventWebhookDeliveries)
    .set({ nextAttemptAt: new Date(now.getTime() + LEASE_MS) })
    .where(sql`${eventWebhookDeliveries.id} IN (${claimable})`)
    .returning()
  if (claimed.length === 0) return 0
  const subIds = [...new Set(claimed.map((d) => d.subscriptionId))]
  const subs = new Map(
    (await db.select().from(eventWebhookSubscriptions).where(inArray(eventWebhookSubscriptions.id, subIds))).map((s) => [s.id, s])
  )
  // Deliveries of one subscription run one after the other (its window
  // and stats are read-modify-write); subscriptions run side by side.
  const bySub = new Map<string, typeof claimed>()
  for (const d of claimed) bySub.set(d.subscriptionId, [...(bySub.get(d.subscriptionId) ?? []), d])
  const queue = [...bySub.entries()]
  const worker = async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      const [subId, deliveries] = next
      const sub = subs.get(subId)
      if (!sub) continue
      for (const delivery of deliveries.sort((a, b) => (a.createdAt < b.createdAt ? -1 : 1))) {
        try {
          const stop = await deliverOne(sub, delivery)
          if (stop) break
        } catch (err) {
          console.error(`[event-webhooks] delivery failed`, err)
        }
      }
    }
  }
  await Promise.all(Array.from({ length: Math.min(CONCURRENCY, queue.length) }, worker))
  return claimed.length
}

/** One attempt. Returns true when the subscription stops (suspended or gone). */
async function deliverOne(sub: EventWebhookSubscription, delivery: typeof eventWebhookDeliveries.$inferSelect): Promise<boolean> {
  const now = new Date()
  let body: string
  if (delivery.kind === `terminated`) {
    body = JSON.stringify(delivery.payload)
  } else {
    // §Webhook event delivery: `cursor` = the watermark at this attempt.
    const cursor = encodeEventCursor(await watermarkOf(sub), now.getTime())
    body = JSON.stringify({ ...delivery.payload, cursor })
  }
  const secrets: string[] = []
  const current = openSecret(sub.secretCiphertext, eventWebhookSecretSlot(sub.id))
  const previous =
    sub.previousSecretUntil && sub.previousSecretUntil > now ? openSecret(sub.previousSecretCiphertext, eventWebhookSecretSlot(sub.id, true)) : null
  if (previous) secrets.push(previous)
  if (current) secrets.push(current)

  let verdict: ReturnType<typeof classifyDelivery>
  if (secrets.length === 0 || Buffer.byteLength(body) > WEBHOOK_LIMITS.maxBodyBytes) {
    // Unsignable, or over the delivery profile's 256 KiB: never sent.
    verdict = { kind: `abandon`, lastError: `http_4xx` }
  } else {
    const sent = await postWebhook(sub, secrets, delivery.webhookId, body, WEBHOOK_LIMITS.deliveryTimeoutMs)
    if (`response` in sent) await sent.response.body?.cancel().catch(() => {})
    verdict = classifyDelivery(`response` in sent ? { status: sent.response.status } : sent)
  }

  const attempts = delivery.attempts + 1
  const delay = verdict.kind === `retry` ? nextAttemptDelayMs(attempts) : null
  const status = verdict.kind === `ok` ? `delivered` : verdict.kind === `retry` && delay !== null ? `pending` : `abandoned`
  const ok = verdict.kind === `ok`
  const lastError = verdict.kind === `ok` ? null : verdict.lastError
  const step = recordDeliveryAttempt(
    { startedAtMs: sub.windowStartedAt?.getTime() ?? null, attempts: sub.windowAttempts, failures: sub.windowFailures },
    now.getTime(),
    ok
  )
  const suspend = step.suspend && sub.active && delivery.kind !== `terminated`
  await db.transaction(async (tx) => {
    await tx
      .update(eventWebhookDeliveries)
      .set({
        attempts,
        status,
        lastError,
        firstAttemptAt: delivery.firstAttemptAt ?? now,
        nextAttemptAt: delay !== null ? new Date(now.getTime() + delay) : now,
        ...(ok ? { deliveredAt: now } : {}),
      })
      .where(eq(eventWebhookDeliveries.id, delivery.id))
    if (delivery.kind === `terminated` && status !== `pending`) {
      await tx.delete(eventWebhookSubscriptions).where(eq(eventWebhookSubscriptions.id, sub.id))
      return
    }
    await tx
      .update(eventWebhookSubscriptions)
      .set({
        ...(ok ? { lastDeliveryAt: now, lastError: null, failedSince: null } : { lastError, failedSince: sub.failedSince ?? now }),
        windowStartedAt: new Date(step.window.startedAtMs!),
        windowAttempts: step.window.attempts,
        windowFailures: step.window.failures,
        ...(suspend ? { active: false } : {}),
      })
      .where(eq(eventWebhookSubscriptions.id, sub.id))
  })
  // The next attempt of this subscription reads the stats this one wrote.
  Object.assign(sub, {
    windowStartedAt: new Date(step.window.startedAtMs!),
    windowAttempts: step.window.attempts,
    windowFailures: step.window.failures,
    ...(ok ? { lastDeliveryAt: now, lastError: null, failedSince: null } : { lastError, failedSince: sub.failedSince ?? now }),
    ...(suspend ? { active: false } : {}),
  })
  if (suspend) {
    // Suspended: the claimed rest goes back to due-now for after the refresh.
    await db
      .update(eventWebhookDeliveries)
      .set({ nextAttemptAt: now })
      .where(and(eq(eventWebhookDeliveries.subscriptionId, sub.id), eq(eventWebhookDeliveries.status, `pending`), gt(eventWebhookDeliveries.nextAttemptAt, now)))
  }
  return suspend || (delivery.kind === `terminated` && status !== `pending`)
}

// ── the sweep ────────────────────────────────────────────────────────

const OUTBOX_KEEP_MS = DAY_MS

/** Expired subscriptions go (§Subscription TTL); a no-expiry one suspended
 *  for `noExpiryDropAfterMs` is terminated (its only backstop); finished
 *  outbox rows are kept a day. */
export async function sweepWebhookSubscriptions(now: Date = new Date()): Promise<void> {
  await db
    .delete(eventWebhookSubscriptions)
    .where(and(isNotNull(eventWebhookSubscriptions.expiresAt), lte(eventWebhookSubscriptions.expiresAt, now)))
  await db
    .delete(eventWebhookDeliveries)
    .where(and(ne(eventWebhookDeliveries.status, `pending`), lt(eventWebhookDeliveries.createdAt, new Date(now.getTime() - OUTBOX_KEEP_MS))))
  // A terminated row whose envelope never finished (a crash) goes too.
  await db
    .delete(eventWebhookSubscriptions)
    .where(lt(eventWebhookSubscriptions.terminatedAt, new Date(now.getTime() - OUTBOX_KEEP_MS)))
  const dead = await db
    .select({ id: eventWebhookSubscriptions.id })
    .from(eventWebhookSubscriptions)
    .where(
      and(
        isNull(eventWebhookSubscriptions.expiresAt),
        eq(eventWebhookSubscriptions.active, false),
        isNull(eventWebhookSubscriptions.terminatedAt),
        lt(eventWebhookSubscriptions.failedSince, new Date(now.getTime() - WEBHOOK_LIMITS.noExpiryDropAfterMs))
      )
    )
    .orderBy(asc(eventWebhookSubscriptions.id))
  for (const { id } of dead) {
    await db.transaction(async (tx) => {
      const [sub] = await tx
        .select()
        .from(eventWebhookSubscriptions)
        .where(and(eq(eventWebhookSubscriptions.id, id), isNull(eventWebhookSubscriptions.terminatedAt)))
        .for(`update`, { skipLocked: true })
      if (!sub) return
      await terminate(
        tx,
        sub,
        { code: EVENTS_ERRORS.callbackEndpointError, message: `Callback endpoint error`, data: { reason: sub.lastError ?? `connection_refused` } },
        now
      )
    })
  }
}

// ── scheduling ───────────────────────────────────────────────────────

const TICK_MS = 5_000
const SWEEP_MS = 60_000
const KICK_DEBOUNCE_MS = 250

let started = false

/** Starts the passes on this node (lib/emcp/schedulers.ts): a tick, the
 *  `events_seq` NOTIFY (debounced) and the sweep. Offers `webhook` in
 *  every descriptor's `delivery` from then on. */
export function startEventWebhooks(): void {
  if (started) return
  started = true
  enableWebhookDelivery()
  let running = false
  let again = false
  const run = async () => {
    if (running) {
      again = true
      return
    }
    running = true
    try {
      do {
        again = false
        await enqueueWebhookEvents()
        while ((await deliverDueWebhooks()) >= 50) {
          // a full batch: there may be more due
        }
      } while (again)
    } catch (err) {
      console.error(`[event-webhooks] pass failed`, err)
    } finally {
      running = false
    }
  }
  let kick: ReturnType<typeof setTimeout> | null = null
  const wake = () => {
    if (kick) return
    kick = setTimeout(() => {
      kick = null
      void run()
    }, KICK_DEBOUNCE_MS)
    ;(kick as { unref?: () => void }).unref?.()
  }
  listenChannel(EVENTS_SEQ_CHANNEL, wake, { onReconnect: wake })
  ;(setInterval(() => void run(), TICK_MS) as { unref?: () => void }).unref?.()
  ;(
    setInterval(() => {
      void sweepWebhookSubscriptions().catch((err) => console.error(`[event-webhooks] sweep failed`, err))
    }, SWEEP_MS) as { unref?: () => void }
  ).unref?.()
}
