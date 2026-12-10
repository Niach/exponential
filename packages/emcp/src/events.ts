// #EXP-2677 (fixtures/events.json): the event log v2's pure rules: the
// subject + board an event is about, the one `issue.updated` diff, and which
// session ends emit `session.ended`. The fixture is the contract; the server
// (apps/web/src/lib/events.ts) calls these.
import { hmac } from "@noble/hashes/hmac.js"
import { sha256 } from "@noble/hashes/sha2.js"
import { bytesToHex } from "@noble/hashes/utils.js"
import fixture from "../fixtures/events.json" with { type: "json" }
import { canonicalJson } from "./pure"

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i

const uuid = (value: unknown): string | null => (typeof value === `string` && UUID.test(value) ? value.toLowerCase() : null)

export interface EventAbout {
  subject: string | null
  boardId: string | null
}

/** The resource URI and board an event is about, derived from its name and
 *  payload (a writer may name its own subject instead). */
export function eventAbout(name: string, payload: Record<string, unknown> | null | undefined): EventAbout {
  const p = payload ?? {}
  const boardId = uuid(p.boardId)
  const issue = uuid(p.issueId)
  if (name.startsWith(`comment.`)) {
    const comment = uuid(p.commentId)
    if (comment) return { subject: `exp://comments/${comment}`, boardId }
  }
  if (name.startsWith(`session.`)) {
    const session = uuid(p.sessionId)
    if (session) return { subject: `exp://sessions/${session}`, boardId: null }
  }
  if (name.startsWith(`pr.`)) {
    const pr = uuid(p.pullRequestId)
    if (pr) return { subject: `exp://pull-requests/${pr}`, boardId: null }
  }
  return { subject: issue ? `exp://issues/${issue}` : null, boardId }
}

/** The issue columns an `issue.updated` reports (anything else, e.g.
 *  updatedAt or a derived column, never counts as a change). */
export const ISSUE_UPDATED_FIELDS = [
  `title`,
  `description`,
  `status`,
  `statusId`,
  `priority`,
  `assigneeId`,
  `assigneeAgentId`,
  `estimate`,
  `dueDate`,
  `boardId`,
  `sortOrder`,
  `duplicateOfId`,
] as const

/** Named in `fields` only, never carried as a value (too large; read the issue). */
const NAMED_ONLY = new Set<string>([`description`])

const norm = (value: unknown): unknown => (value instanceof Date ? value.toISOString() : (value ?? null))

export interface IssueUpdatedDiff {
  fields: string[]
  changes: Record<string, { from: unknown; to: unknown }>
}

/** The one `issue.updated` of a write, or null when nothing tracked changed. */
export function issueUpdatedDiff(before: Record<string, unknown>, after: Record<string, unknown>): IssueUpdatedDiff | null {
  const fields: string[] = []
  const changes: IssueUpdatedDiff[`changes`] = {}
  for (const field of [...ISSUE_UPDATED_FIELDS].sort()) {
    if (!(field in before) && !(field in after)) continue
    const from = norm(before[field])
    const to = norm(after[field])
    if (from === to) continue
    fields.push(field)
    if (!NAMED_ONLY.has(field)) changes[field] = { from, to }
  }
  return fields.length ? { fields, changes } : null
}

/** #EXP-2671: a mirrored subagent row (subagent_key set) emits no `session.ended`. */
export function emitsSessionEnded(row: { subagentKey: string | null }): boolean {
  return row.subagentKey === null
}

// ── #EXP-2678 (P2): SEP-3415 `io.modelcontextprotocol/events` on /api/mcp ──


/** The extension id (SEP-3415 §Capability Negotiation). */
export const EVENTS_EXTENSION = fixture.mcp.extensionId
/** What the server declares under `capabilities.extensions[EVENTS_EXTENSION]`. */
export const EVENTS_CAPABILITY = fixture.mcp.capability as Record<string, unknown>
/** SEP-3415 §Error Handling: the extension's JSON-RPC error codes. */
export const EVENTS_ERRORS = fixture.mcp.errors as {
  invalidParams: number
  notFound: number
  forbidden: number
  resourceExhausted: number
  unsupported: number
  callbackEndpointError: number
}
export const EVENTS_LIMITS = fixture.mcp.limits as {
  maxEventsDefault: number
  maxEventsMax: number
  nextPollMs: number
  heartbeatMsDefault: number
  heartbeatMsMin: number
  heartbeatMsMax: number
  streamsPerPrincipal: number
}
/** The subscription filter every event type takes (`inputSchema`). */
export const EVENT_INPUT_SCHEMA = fixture.mcp.inputSchema as Record<string, unknown>
export const SUBSCRIPTION_ID_META = `io.modelcontextprotocol/subscriptionId`

export interface EventFilter {
  teamId?: string
  boardId?: string
  issueId?: string
  sessionId?: string
}

/** The subscription `arguments` as a filter, or an error message (InvalidParams). */
export function parseEventFilter(args: unknown): EventFilter | string {
  if (args === undefined || args === null) return {}
  if (typeof args !== `object` || Array.isArray(args)) return `arguments must be an object`
  const out: EventFilter = {}
  for (const [key, value] of Object.entries(args as Record<string, unknown>)) {
    if (key !== `teamId` && key !== `boardId` && key !== `issueId` && key !== `sessionId`) return `unknown argument ${key}`
    const id = uuid(value)
    if (!id) return `${key} must be a uuid`
    out[key] = id
  }
  return out
}

/** The ordering key of a row: (tx_id, seq) (events.json `tx_id`). */
export interface EventPosition {
  txId: string
  seq: number
}

const CURSOR = /^e1\.(\d+)\.(\d+)\.(\d+)$/

/** The opaque SEP-3415 cursor: the position plus when it was issued (for `truncated`). */
export function encodeEventCursor(position: EventPosition, issuedAtMs: number): string {
  return `e1.${position.txId}.${position.seq}.${Math.floor(issuedAtMs)}`
}

export function decodeEventCursor(cursor: string): { position: EventPosition; issuedAtMs: number } | null {
  const m = CURSOR.exec(cursor)
  if (!m) return null
  return { position: { txId: m[1]!, seq: Number(m[2]) }, issuedAtMs: Number(m[3]) }
}

/** Whether `a` sorts after `b` ((tx_id, seq) order; tx ids compare as integers). */
export function positionAfter(a: EventPosition, b: EventPosition): boolean {
  const ta = BigInt(a.txId)
  const tb = BigInt(b.txId)
  return ta !== tb ? ta > tb : a.seq > b.seq
}

/** A cursor older than the retention lost events (SEP-3415 §Cursor Lifecycle: `truncated`). */
export function cursorTruncated(issuedAtMs: number, nowMs: number, retentionDays: number): boolean {
  return issuedAtMs < nowMs - retentionDays * 24 * 60 * 60 * 1000
}

export interface EventRowLike {
  teamId: string
  name: string
  boardId: string | null
  subject: string | null
  sessionId: string | null
  payload: Record<string, unknown> | null
}

/** Whether a row matches a subscription (the dispatcher's in-memory twin of
 *  the poll query). */
export function eventMatches(row: EventRowLike, names: readonly string[], filter: EventFilter): boolean {
  if (!names.includes(row.name)) return false
  if (filter.teamId && row.teamId !== filter.teamId) return false
  if (filter.boardId && row.boardId !== filter.boardId) return false
  if (filter.issueId && (row.payload ?? {}).issueId !== filter.issueId) return false
  if (filter.sessionId && row.subject !== `exp://sessions/${filter.sessionId}` && row.sessionId !== filter.sessionId) {
    return false
  }
  return true
}

/** The names a poll or stream may name: a builtin, an observability name,
 *  or one the team has seen or declared (`known`); anything else is NotFound. */
export function eventNameKnown(name: string, builtins: readonly string[], known: ReadonlySet<string>): boolean {
  return builtins.includes(name) || known.has(name)
}

/** One `EventOccurrence` (SEP-3415 §Poll-Based Delivery). */
export function eventOccurrence(row: { id: string; name: string; createdAt: Date | string; payload: Record<string, unknown> | null }) {
  return {
    eventId: row.id,
    name: row.name,
    timestamp: row.createdAt instanceof Date ? row.createdAt.toISOString() : new Date(row.createdAt).toISOString(),
    data: row.payload ?? {},
  }
}

/** The `payloadSchema` of a builtin (permissive for a custom name). */
export function eventPayloadSchema(name: string): Record<string, unknown> {
  const schemas = fixture.mcp.payloadSchemas as Record<string, Record<string, unknown>>
  return schemas[name] ?? { type: `object` }
}

// ── #EXP-2679 (P3): SEP-3415 §Webhook-Based Delivery (fixtures `webhook`) ──
// Browser-safe like the rest of this file (@noble/hashes, no node:crypto).

export { canonicalJson } from "./pure"

/** The webhook knobs (TTL grant, retry schedule, timeouts, suspension). */
export const WEBHOOK_LIMITS = fixture.webhook.limits as {
  ttlDefaultMs: number
  ttlMinMs: number
  ttlMaxMs: number
  retryDelaysMs: number[]
  deliveryTimeoutMs: number
  verificationTimeoutMs: number
  verificationCacheMs: number
  maxBodyBytes: number
  secretGraceMs: number
  pendingPerSubscription: number
  noExpiryDropAfterMs: number
  suspension: { windowMs: number; minAttempts: number; failureRate: number }
  listenLifetimeMs: number
  listenPollMs: number
}

/** §Webhook delivery status `lastError` / CallbackEndpointError `data.reason`. */
export type WebhookErrorCategory = `connection_refused` | `timeout` | `tls_error` | `http_4xx` | `http_5xx` | `challenge_failed`

const SECRET_PREFIX = `whsec_`
const BASE64 = /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/

function base64ToBytes(text: string): Uint8Array {
  const bin = atob(text)
  const out = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i)
  return out
}

function bytesToBase64(bytes: Uint8Array): string {
  let bin = ``
  for (const b of bytes) bin += String.fromCharCode(b)
  return btoa(bin)
}

/** §Webhook security "Secret generation": `whsec_` + standard base64 of 24
 *  to 64 bytes → the key bytes, else an InvalidParams message. */
export function parseWebhookSecret(secret: unknown): Uint8Array | string {
  if (typeof secret !== `string` || !secret.startsWith(SECRET_PREFIX)) return `delivery.secret must be whsec_ + base64`
  const body = secret.slice(SECRET_PREFIX.length)
  if (!body || !BASE64.test(body)) return `delivery.secret must be whsec_ + base64`
  const bytes = base64ToBytes(body)
  if (bytes.length < 24 || bytes.length > 64) return `delivery.secret must decode to 24..64 bytes`
  return bytes
}

/** §Subscription identity "Derived id": `sub_` + 16 hex of SHA-256 over the
 *  canonical key `[principal, url, name, arguments]`. */
export function webhookSubscriptionId(principal: string, url: string, name: string, args: unknown): string {
  const key = canonicalJson([principal, url, name, args ?? {}])
  return `sub_${bytesToHex(sha256(utf8(key))).slice(0, 16)}`
}

const utf8 = (text: string) => new TextEncoder().encode(text)

/** §Webhook security "Signature scheme": one `v1,<base64 HMAC-SHA256>` per
 *  secret over `id.timestamp.body`, space-separated (rotation dual-signs). */
export function signWebhook(secrets: readonly string[], webhookId: string, timestampSec: number, body: string): string {
  const content = utf8(`${webhookId}.${timestampSec}.${body}`)
  return secrets
    .map((secret) => {
      const key = parseWebhookSecret(secret)
      if (typeof key === `string`) throw new Error(key)
      return `v1,${bytesToBase64(hmac(sha256, key, content))}`
    })
    .join(` `)
}

const WEBHOOK_ID = /^[A-Za-z0-9_-]{1,64}$/

/** §Webhook security: `msg_<random>` for an event, `msg_<type>_<random>` for
 *  a control envelope; letters, digits, `_` and `-` only, never the eventId. */
export function webhookMessageId(kind: `event` | `gap` | `terminated` | `verification`, random: string): string {
  const id = kind === `event` ? `msg_${random}` : `msg_${kind}_${random}`
  if (!WEBHOOK_ID.test(id)) throw new Error(`bad webhook id`)
  return id
}

/** §Subscription TTL: the grant (epoch ms) or null = no expiry. Absent =
 *  the default; null = no expiry (only when asked; we persist durably);
 *  finite = clamped up to the floor and down to the cap (the event retention). */
export function grantTtl(ttlMs: number | null | undefined, nowMs: number): number | null {
  if (ttlMs === null) return null
  const ask = ttlMs === undefined || !Number.isFinite(ttlMs) ? WEBHOOK_LIMITS.ttlDefaultMs : Math.floor(ttlMs)
  return nowMs + Math.min(Math.max(ask, WEBHOOK_LIMITS.ttlMinMs), WEBHOOK_LIMITS.ttlMaxMs)
}

export type DeliveryVerdict =
  | { kind: `ok` }
  | { kind: `retry`; lastError: WebhookErrorCategory }
  | { kind: `abandon`; lastError: WebhookErrorCategory }

/** §Webhook event delivery: 2xx = accepted; 410 and 413 = non-retryable
 *  for that message; anything else retries (a refused redirect reads as 4xx). */
export function classifyDelivery(outcome: { status: number } | { error: WebhookErrorCategory }): DeliveryVerdict {
  if (`error` in outcome) return { kind: `retry`, lastError: outcome.error }
  const { status } = outcome
  if (status >= 200 && status < 300) return { kind: `ok` }
  if (status === 410 || status === 413) return { kind: `abandon`, lastError: `http_4xx` }
  return { kind: `retry`, lastError: status >= 500 ? `http_5xx` : `http_4xx` }
}

/** When attempt `attempts + 1` is due after `attempts` failed ones, or null
 *  = give up (bounded: `retryDelaysMs.length` attempts within ~15 min). */
export function nextAttemptDelayMs(attempts: number): number | null {
  return attempts < WEBHOOK_LIMITS.retryDelaysMs.length ? WEBHOOK_LIMITS.retryDelaysMs[attempts]! : null
}

/** §Webhook event delivery "safe-to-persist watermark": just before the
 *  oldest still-pending event, else everything enqueued. */
export function webhookWatermark(enqueued: EventPosition, oldestPending: EventPosition | null): EventPosition {
  if (!oldestPending) return enqueued
  return { txId: oldestPending.txId, seq: Math.max(0, oldestPending.seq - 1) }
}

export interface DeliveryWindow {
  startedAtMs: number | null
  attempts: number
  failures: number
}

/** §Webhook event delivery "Suspension": one attempt into the failure
 *  window (a fresh one after `windowMs`); suspend above `failureRate` over at
 *  least `minAttempts` attempts. */
export function recordDeliveryAttempt(window: DeliveryWindow, nowMs: number, ok: boolean): { window: DeliveryWindow; suspend: boolean } {
  const { windowMs, minAttempts, failureRate } = WEBHOOK_LIMITS.suspension
  const fresh = window.startedAtMs === null || nowMs - window.startedAtMs >= windowMs
  const base = fresh ? { startedAtMs: nowMs, attempts: 0, failures: 0 } : window
  const next = { startedAtMs: base.startedAtMs, attempts: base.attempts + 1, failures: base.failures + (ok ? 0 : 1) }
  return { window: next, suspend: next.attempts >= minAttempts && next.failures / next.attempts > failureRate }
}
