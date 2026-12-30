// #VAPP-325 (relay option A; @exp/eengine fixtures/ports.json `inbound.relay`
// and the `$comment` PUBLIC RELAY paragraph = the spec): a public service
// (Shopify, GitHub, ...) posts a webhook to the SERVER at
// `POST /api/apps/hooks/device/<device>.<token>/<path>`; the server hands it
// to that member's desktop over the steer relay.
//
// The body lives ONLY in this process's memory (the `calls` Map below) until
// the device claims it over its own authenticated API (`apps.claimDeviceHook`)
// or the call expires; it is never stored. Only the call id goes down the
// relay and only the device's status comes back (VAPP-43 holds: the relay
// carries no content). The audit row (`device_hook_deliveries`) has the
// device, a token digest, the byte count, the status and the time, never the
// body or the token; the per (device, token) rate cap counts those rows.
import { createHash, randomUUID } from "node:crypto"
import ports from "@exp/eengine/fixtures/ports.json" with { type: "json" }
import { and, between, eq, exists, gt, isNull, lt, notBetween, or, sql } from "drizzle-orm"
import { alias } from "drizzle-orm/pg-core"
import { db as defaultDb } from "@/db/connection"
import { deviceHookDeliveries, devices } from "@/db/schema"
import { TokenBucketLimiter } from "@/lib/widget/rate-limit"
import { getSteerRelayConfig, relayPostHookCall, type RelayDevice, type RelayHookOutcome } from "@/lib/steer"

type Db = typeof defaultDb

/** The fixture's constants (never retyped). */
export const DEVICE_HOOK = { maxBody: ports.inbound.maxBody, ...ports.inbound.relay } as const

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const TOKEN = /^[0-9a-f]{32,128}$/i
const PATH_MAX = 1024
// A path segment run: no control characters, no backslash.
const PATH = /^[^\u0000-\u001f\u007f\\]*$/
const DAY_MS = 24 * 60 * 60 * 1000
/** How long a token the device took a delivery for keeps its own limit. */
const TAKEN_MS = DEVICE_HOOK.takenDays * DAY_MS

export type DeviceHookError = `tooLarge` | `unknown` | `rateLimited` | `offline`

const STATUS: Record<DeviceHookError, number> = {
  tooLarge: 413,
  unknown: 404,
  rateLimited: 429,
  offline: DEVICE_HOOK.offlineStatus,
}

const json = (status: number, body: Record<string, unknown> | null) =>
  // A null-body status (204, 205, 304) answers without one.
  status === 204 || status === 205 || status === 304
    ? new Response(null, { status })
    : new Response(JSON.stringify(body), { status, headers: { "content-type": `application/json` } })
const refuse = (error: DeviceHookError) => json(STATUS[error], { ok: false, error })

/** One relayed request, held in memory until claimed or expired. */
interface PendingHook {
  callId: string
  userId: string
  steerDeviceId: string
  path: string
  headers: [string, string][]
  body: Uint8Array
  expiresAt: number
}

/** A device's deliveries for tokens it has not taken lately, together (the
 *  server cannot tell a token of its own from any other). */
const newTokens = new TokenBucketLimiter({ capacity: DEVICE_HOOK.newCallsPerMinute, refillPerHour: DEVICE_HOOK.newCallsPerMinute * 60 })

const calls = new Map<string, PendingHook>()

/** What the device gets for a claimed call. */
export interface ClaimedDeviceHook {
  path: string
  headers: [string, string][]
  /** The raw body, standard base64. */
  body: string
}

/** Claim `callId` for the member's steer device: their own, unexpired,
 *  unclaimed call on that device, once; else null (one answer for every
 *  miss). The call leaves memory on a claim. */
export function claimDeviceHook(input: { callId: string; userId: string; steerDeviceId: string }, now: number = Date.now()): ClaimedDeviceHook | null {
  const call = calls.get(input.callId)
  if (!call) return null
  if (call.expiresAt <= now) {
    calls.delete(input.callId)
    return null
  }
  if (call.userId !== input.userId || call.steerDeviceId !== input.steerDeviceId) return null
  calls.delete(input.callId)
  return { path: call.path, headers: call.headers, body: Buffer.from(call.body).toString(`base64`) }
}

/** The audit/rate-cap store (the DB by default; tests inject one). */
export interface DeviceHookStore {
  /** The device row's owner and steer deviceId, or null. */
  findDevice(id: string): Promise<{ userId: string; steerDeviceId: string } | null>
  /** Deliveries for (device, token digest) since `since`. */
  countSince(deviceId: string, tokenDigest: string, since: Date): Promise<number>
  /** Whether the device took a delivery for the token since `since`. */
  taken(deviceId: string, tokenDigest: string, since: Date): Promise<boolean>
  /** Opens a delivery row (status null = in flight); returns its id. */
  begin(row: { deviceId: string; tokenDigest: string; bytes: number; createdAt: Date }): Promise<string>
  /** Settles it. */
  finish(id: string, status: number, code: string | null): Promise<void>
}

export function dbDeviceHookStore(db: Db = defaultDb): DeviceHookStore {
  return {
    async findDevice(id) {
      const [row] = await db.select({ userId: devices.userId, steerDeviceId: devices.deviceId }).from(devices).where(eq(devices.id, id)).limit(1)
      return row ?? null
    },
    async countSince(deviceId, tokenDigest, since) {
      const [row] = await db
        .select({ n: sql<number>`count(*)::int` })
        .from(deviceHookDeliveries)
        .where(and(eq(deviceHookDeliveries.deviceId, deviceId), eq(deviceHookDeliveries.tokenDigest, tokenDigest), gt(deviceHookDeliveries.createdAt, since)))
      return row?.n ?? 0
    },
    async taken(deviceId, tokenDigest, since) {
      const [row] = await db
        .select({ id: deviceHookDeliveries.id })
        .from(deviceHookDeliveries)
        .where(
          and(
            eq(deviceHookDeliveries.deviceId, deviceId),
            eq(deviceHookDeliveries.tokenDigest, tokenDigest),
            gt(deviceHookDeliveries.createdAt, since),
            between(deviceHookDeliveries.status, 200, 299)
          )
        )
        .limit(1)
      return row !== undefined
    },
    async begin(row) {
      const [inserted] = await db.insert(deviceHookDeliveries).values(row).returning({ id: deviceHookDeliveries.id })
      return inserted!.id
    },
    async finish(id, status, code) {
      await db.update(deviceHookDeliveries).set({ status, code }).where(eq(deviceHookDeliveries.id, id))
    },
  }
}

export interface DeviceHookDeps {
  store?: DeviceHookStore
  /** Posts `{callId}` to the relay; null = the relay is switched off. */
  relay?: ((callId: string, device: RelayDevice) => Promise<RelayHookOutcome>) | null
  now?: () => Date
}

function defaultRelay(): DeviceHookDeps[`relay`] {
  const config = getSteerRelayConfig()
  return config ? (callId, device) => relayPostHookCall(config, device, callId) : null
}

/** The audit's token digest: a sha256 hex prefix, never the token. */
export function tokenDigest(token: string): string {
  return createHash(`sha256`).update(token).digest(`hex`).slice(0, 32)
}

/** The forwarded headers present on the request (lowercase names). */
function forwardedHeaders(request: Request): [string, string][] {
  const out: [string, string][] = []
  for (const name of DEVICE_HOOK.forwardHeaders) {
    const value = request.headers.get(name)
    if (value !== null) out.push([name, value])
  }
  return out
}

/** The raw body, or null past `maxBody` (the declared length first, then
 *  the bytes actually read). */
async function readBody(request: Request): Promise<Uint8Array | null> {
  const declared = Number(request.headers.get(`content-length`) ?? `0`)
  if (declared > DEVICE_HOOK.maxBody) return null
  if (!request.body) return new Uint8Array(0)
  const reader = request.body.getReader()
  const chunks: Uint8Array[] = []
  let size = 0
  for (;;) {
    const { done, value } = await reader.read()
    if (done) break
    size += value.byteLength
    if (size > DEVICE_HOOK.maxBody) {
      await reader.cancel().catch(() => {})
      return null
    }
    chunks.push(value)
  }
  const out = new Uint8Array(size)
  let at = 0
  for (const chunk of chunks) {
    out.set(chunk, at)
    at += chunk.byteLength
  }
  return out
}

/** One public delivery: `hook` = `<device>.<token>`, `rest` = the path after it. */
export async function handleDeviceHookDelivery(request: Request, hook: string, rest: string, deps: DeviceHookDeps = {}): Promise<Response> {
  const body = await readBody(request)
  if (!body) return refuse(`tooLarge`)
  const dot = hook.indexOf(`.`)
  const deviceId = dot < 0 ? `` : hook.slice(0, dot)
  const token = dot < 0 ? `` : hook.slice(dot + 1)
  if (!UUID.test(deviceId) || !TOKEN.test(token) || rest.length > PATH_MAX || !PATH.test(rest)) return refuse(`unknown`)
  const store = deps.store ?? dbDeviceHookStore()
  const device = await store.findDevice(deviceId.toLowerCase())
  if (!device) return refuse(`unknown`)
  const now = deps.now?.() ?? new Date()
  const digest = tokenDigest(token)
  const taken = await store.taken(deviceId.toLowerCase(), digest, new Date(now.getTime() - TAKEN_MS))
  if (!taken && !newTokens.tryTake(deviceId.toLowerCase(), now.getTime()).ok) return refuse(`rateLimited`)
  if ((await store.countSince(deviceId.toLowerCase(), digest, new Date(now.getTime() - 60_000))) >= DEVICE_HOOK.callsPerMinute) return refuse(`rateLimited`)
  // The row lands before the relay's wait, so in-flight deliveries count.
  const rowId = await store.begin({ deviceId: deviceId.toLowerCase(), tokenDigest: digest, bytes: body.byteLength, createdAt: now })
  const relay = deps.relay === undefined ? defaultRelay() : deps.relay
  if (!relay) {
    await store.finish(rowId, STATUS.offline, `relay_off`).catch(() => {})
    return refuse(`offline`)
  }
  const callId = randomUUID()
  calls.set(callId, {
    callId,
    userId: device.userId,
    steerDeviceId: device.steerDeviceId,
    path: `/hooks/${token}/${rest}`,
    headers: forwardedHeaders(request),
    body,
    expiresAt: now.getTime() + DEVICE_HOOK.answerTimeoutMs,
  })
  // A request that dies mid-wait still frees the body.
  const timer = setTimeout(() => calls.delete(callId), DEVICE_HOOK.answerTimeoutMs)
  ;(timer as { unref?: () => void }).unref?.()
  try {
    const outcome = await relay(callId, { userId: device.userId, deviceId: device.steerDeviceId }).catch((): RelayHookOutcome => ({ delivered: false, reason: `relay_error` }))
    if (!outcome.delivered) {
      await store.finish(rowId, STATUS.offline, outcome.reason).catch(() => {})
      return refuse(`offline`)
    }
    const ok = outcome.status >= 200 && outcome.status < 300
    const code = ok ? null : (outcome.code ?? `failed`)
    await store.finish(rowId, outcome.status, code).catch(() => {})
    return json(outcome.status, ok ? { ok: true } : { ok: false, error: code })
  } finally {
    clearTimeout(timer)
    calls.delete(callId)
  }
}

/** The watchdog: delivery rows older than a day, but for the last one the
 *  device took per token (`TAKEN_MS`). */
export async function pruneDeviceHookDeliveries(now: Date = new Date(), db: Db = defaultDb): Promise<number> {
  const old = new Date(now.getTime() - DAY_MS)
  const newer = alias(deviceHookDeliveries, `newer`)
  const gone = await db
    .delete(deviceHookDeliveries)
    .where(
      and(
        lt(deviceHookDeliveries.createdAt, old),
        or(
          lt(deviceHookDeliveries.createdAt, new Date(now.getTime() - TAKEN_MS)),
          isNull(deviceHookDeliveries.status),
          notBetween(deviceHookDeliveries.status, 200, 299),
          exists(
            db
              .select({ id: newer.id })
              .from(newer)
              .where(
                and(
                  eq(newer.deviceId, deviceHookDeliveries.deviceId),
                  eq(newer.tokenDigest, deviceHookDeliveries.tokenDigest),
                  gt(newer.createdAt, deviceHookDeliveries.createdAt),
                  between(newer.status, 200, 299)
                )
              )
          )
        )
      )
    )
    .returning({ id: deviceHookDeliveries.id })
  return gone.length
}
