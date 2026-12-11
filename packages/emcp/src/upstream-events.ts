// #EXP-2680 (event core P5): UPSTREAM MCP EVENTS into the team event log.
// Pure and byte-locked by `fixtures/upstream.json` `events` (its `$comment`
// is the spec): whether a server advertises the Events extension (SEP-3415),
// which delivery a subscription uses, the re-emitted event name, payload and
// idempotency key, the Standard Webhooks signature check of a webhook
// delivery and the classification of its body. Server only (node:crypto).
import { createHash, createHmac, randomBytes, timingSafeEqual } from "node:crypto"

import fixture from "../fixtures/upstream.json" with { type: "json" }
import { canonicalJson } from "./pure"

export const UPSTREAM_EVENTS = fixture.events

export type EventDeliveryMode = `poll` | `push` | `webhook`
export type EventDelivery = `webhook` | `poll` | `device` | `noDelivery`

/** One occurrence as the server sends it (§Event Occurrences). */
export interface UpstreamOccurrence {
  eventId: string
  name: string
  timestamp: string
  data: unknown
  cursor?: string | null
}

const isObject = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === `object` && !Array.isArray(value)

/** The server's discover (or initialize) capabilities: does it offer the
 *  Events extension, and does it announce `notifications/events/list_changed`. */
export function eventsAdvertised(capabilities: unknown): { advertised: boolean; listChanged: boolean } {
  const extensions = isObject(capabilities) ? capabilities.extensions : null
  const entry = isObject(extensions) ? extensions[UPSTREAM_EVENTS.extension] : null
  if (!isObject(entry)) return { advertised: false, listChanged: false }
  return { advertised: true, listChanged: entry.listChanged === true }
}

/** How a subscription to an event with these descriptor modes is delivered. */
export function eventDelivery(modes: readonly string[], route: `server` | `device`, ingressHttps: boolean): EventDelivery {
  if (route === `device`) return modes.includes(`push`) ? `device` : `noDelivery`
  if (ingressHttps && modes.includes(`webhook`)) return `webhook`
  if (modes.includes(`poll`)) return `poll`
  return `noDelivery`
}

function serverSegment(server: string): string {
  const slug = (text: string) => text.replace(/^-+|-+$/g, ``)
  const cut = slug(slug(server.toLowerCase().replace(/[^a-z0-9]+/g, `-`)).slice(0, UPSTREAM_EVENTS.serverSegmentMax))
  return cut || `server`
}

const EVENT_NAME = new RegExp(UPSTREAM_EVENTS.eventNamePattern)

/** `upstream.<server slug>.<name>`, or null when the name cannot be carried. */
export function upstreamEventName(server: string, name: string): string | null {
  if (!EVENT_NAME.test(name)) return null
  const full = `${UPSTREAM_EVENTS.namePrefix}${serverSegment(server)}.${name}`
  return full.length > UPSTREAM_EVENTS.nameMax ? null : full
}

/** The idempotency key of one occurrence: `upstream:<serverId>:<eventId>`. */
export function upstreamEventKey(serverId: string, eventId: string): string {
  const id = eventId.length > UPSTREAM_EVENTS.eventIdMax ? `sha256:${createHash(`sha256`).update(eventId, `utf8`).digest(`hex`)}` : eventId
  return `upstream:${serverId}:${id}`
}

export interface UpstreamEventEmit {
  name: string
  payload: Record<string, unknown>
  origin: string
  idempotencyKey: string
}

/** The ONE team event an occurrence becomes, or null when it is dropped. */
export function upstreamOccurrence(server: { id: string; name: string }, occurrence: UpstreamOccurrence): UpstreamEventEmit | null {
  const name = upstreamEventName(server.name, occurrence.name)
  if (!name) return null
  const payload: Record<string, unknown> = {
    serverId: server.id,
    server: server.name,
    name: occurrence.name,
    eventId: occurrence.eventId,
    timestamp: occurrence.timestamp,
    data: occurrence.data ?? null,
  }
  if (Buffer.byteLength(canonicalJson(payload), `utf8`) > UPSTREAM_EVENTS.payloadMaxBytes) {
    payload.data = null
    payload.dataOmitted = true
  }
  return { name, payload, origin: `upstream:${server.id}`, idempotencyKey: upstreamEventKey(server.id, occurrence.eventId) }
}

export type WebhookBody =
  | { kind: `verification`; challenge: string }
  | { kind: `gap`; cursor: string }
  | { kind: `terminated`; error: Record<string, unknown> }
  | { kind: `event`; occurrence: UpstreamOccurrence }
  | { kind: `invalid` }

/** What one webhook body is (§Webhook event delivery, §Non-event webhook bodies). */
export function webhookBody(body: unknown): WebhookBody {
  if (!isObject(body)) return { kind: `invalid` }
  if (`type` in body) {
    if (body.type === `verification` && typeof body.challenge === `string`) return { kind: `verification`, challenge: body.challenge }
    if (body.type === `gap` && typeof body.cursor === `string`) return { kind: `gap`, cursor: body.cursor }
    if (body.type === `terminated` && isObject(body.error)) return { kind: `terminated`, error: body.error }
    return { kind: `invalid` }
  }
  if (typeof body.eventId !== `string` || typeof body.name !== `string` || typeof body.timestamp !== `string`) return { kind: `invalid` }
  return {
    kind: `event`,
    occurrence: {
      eventId: body.eventId,
      name: body.name,
      timestamp: body.timestamp,
      data: body.data ?? null,
      cursor: typeof body.cursor === `string` ? body.cursor : null,
    },
  }
}

export type WebhookRefusal = keyof typeof UPSTREAM_EVENTS.webhook.httpStatus

/** The HTTP status of an ingress answer. */
export function webhookHttpStatus(outcome: WebhookRefusal): number {
  return UPSTREAM_EVENTS.webhook.httpStatus[outcome]
}

/** The ingress path of a subscription. */
export function upstreamWebhookPath(subscriptionId: string): string {
  return UPSTREAM_EVENTS.webhook.path.replace(`{subscriptionId}`, subscriptionId)
}

/** A fresh `whsec_` secret (§Webhook security: 24..64 random bytes). */
export function newUpstreamWebhookSecret(bytes: Buffer = randomBytes(UPSTREAM_EVENTS.webhook.secretBytes)): string {
  return `${UPSTREAM_EVENTS.webhook.secretPrefix}${bytes.toString(`base64`)}`
}

/** Standard Webhooks: the `v1` signature of one message, base64. */
export function standardWebhookSignature(secret: string, id: string, timestamp: string, body: string): string {
  const key = Buffer.from(secret.startsWith(UPSTREAM_EVENTS.webhook.secretPrefix) ? secret.slice(UPSTREAM_EVENTS.webhook.secretPrefix.length) : secret, `base64`)
  return createHmac(`sha256`, key).update(`${id}.${timestamp}.${body}`, `utf8`).digest(`base64`)
}

/** One delivery's signature check (`signatureCases`): null = verified.
 *  `headers` by lowercase name; `now` in unix seconds. */
export function verifyStandardWebhook(input: {
  headers: Record<string, string | null | undefined>
  body: string
  secret: string
  now: number
}): `missingHeaders` | `stale` | `badSignature` | null {
  const names = UPSTREAM_EVENTS.webhook.headers
  const id = input.headers[names.id]
  const timestamp = input.headers[names.timestamp]
  const signature = input.headers[names.signature]
  if (!id || !timestamp || !signature || !/^\d{1,12}$/.test(timestamp)) return `missingHeaders`
  if (Math.abs(input.now - Number(timestamp)) > UPSTREAM_EVENTS.webhook.toleranceSeconds) return `stale`
  const expected = Buffer.from(standardWebhookSignature(input.secret, id, timestamp, input.body))
  for (const part of signature.split(` `)) {
    const comma = part.indexOf(`,`)
    if (comma <= 0 || part.slice(0, comma) !== `v1`) continue
    const given = Buffer.from(part.slice(comma + 1))
    if (given.length === expected.length && timingSafeEqual(given, expected)) return null
  }
  return `badSignature`
}

/** Is a webhook subscription due for its refresh (`refreshCases`)? */
export function refreshDue(refreshBefore: string | Date | null, now: Date): boolean {
  if (refreshBefore === null) return false
  const at = new Date(refreshBefore).getTime() - UPSTREAM_EVENTS.webhook.refreshAheadSeconds * 1000
  return now.getTime() >= at
}

/** How long until the next `events/poll` (`pollCases`). */
export function pollDelayMs(nextPollMs: number | null | undefined): number {
  const poll = UPSTREAM_EVENTS.poll
  const wanted = typeof nextPollMs === `number` && Number.isFinite(nextPollMs) ? nextPollMs : poll.defaultMs
  return Math.min(poll.maxMs, Math.max(poll.floorMs, wanted))
}
