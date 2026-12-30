// @vitest-environment node
// #VAPP-325: the public device webhook relay (ports.json `inbound.relay`):
// the refusals in their order, the delivered round trip through the claim
// (the body byte-exact, the relay only ever seeing the id), the claim's
// one-answer misses and the rate cap. The store and the relay are injected;
// the database is never touched.
import { describe, expect, it, vi } from "vitest"
import ports from "@exp/eengine/fixtures/ports.json" with { type: "json" }
import type { RelayDevice, RelayHookOutcome } from "@/lib/steer"

vi.mock(`@/db/connection`, () => ({
  db: new Proxy({}, { get: () => { throw new Error(`the database was touched`) } }),
}))

const { DEVICE_HOOK, claimDeviceHook, handleDeviceHookDelivery, tokenDigest } = await import(`@/lib/apps/device-hooks`)
type Store = import("@/lib/apps/device-hooks").DeviceHookStore

const DEVICE = `0b8e4c1a-6f1e-4c55-9a77-3f2d1c0b9a88`
const TOKEN = `a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718`
const USER = `user-1`
const STEER = `steer-device-1`

function fakeStore(known = true) {
  const rows: { id: string; deviceId: string; tokenDigest: string; bytes: number; createdAt: Date; status: number | null; code: string | null }[] = []
  const store: Store = {
    findDevice: async (id) => (known && id === DEVICE ? { userId: USER, steerDeviceId: STEER } : null),
    countSince: async (deviceId, digest, since) => rows.filter((r) => r.deviceId === deviceId && r.tokenDigest === digest && r.createdAt > since).length,
    taken: async (deviceId, digest, since) => rows.some((r) => r.deviceId === deviceId && r.tokenDigest === digest && r.createdAt > since && r.status !== null && r.status < 300),
    begin: async (row) => {
      const id = `row-${rows.length}`
      rows.push({ id, ...row, status: null, code: null })
      return id
    },
    finish: async (id, status, code) => {
      const row = rows.find((r) => r.id === id)!
      row.status = status
      row.code = code
    },
  }
  return { store, rows }
}

const post = (body: BodyInit | null, headers: Record<string, string> = {}) =>
  new Request(`https://example.test/api/apps/hooks/device/${DEVICE}.${TOKEN}/shopify/orders-paid`, { method: `POST`, body, headers })

const neverRelay = async (): Promise<RelayHookOutcome> => {
  throw new Error(`the relay was called`)
}

describe(`device hooks: the fixture's constants`, () => {
  it(`come from ports.json`, () => {
    expect(DEVICE_HOOK.maxBody).toBe(ports.inbound.maxBody)
    expect(DEVICE_HOOK.callsPerMinute).toBe(ports.inbound.relay.callsPerMinute)
    expect(DEVICE_HOOK.answerTimeoutMs).toBe(ports.inbound.relay.answerTimeoutMs)
  })
})

describe(`handleDeviceHookDelivery`, () => {
  it(`413 tooLarge on a declared or an actual body over maxBody, before the device lookup`, async () => {
    const { store, rows } = fakeStore(false)
    const declared = await handleDeviceHookDelivery(post(`{}`, { "content-length": String(DEVICE_HOOK.maxBody + 1) }), `${DEVICE}.${TOKEN}`, `x`, { store, relay: neverRelay })
    expect(declared.status).toBe(413)
    expect(await declared.json()).toEqual({ ok: false, error: `tooLarge` })
    const actual = await handleDeviceHookDelivery(post(new Uint8Array(DEVICE_HOOK.maxBody + 1)), `${DEVICE}.${TOKEN}`, `x`, { store, relay: neverRelay })
    expect(actual.status).toBe(413)
    expect(rows).toHaveLength(0)
  })

  it(`404 unknown on an unknown device or a malformed hook`, async () => {
    const { store, rows } = fakeStore(false)
    const res = await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay: neverRelay })
    expect(res.status).toBe(404)
    expect(await res.json()).toEqual({ ok: false, error: `unknown` })
    const known = fakeStore().store
    for (const hook of [`${DEVICE}`, `not-a-uuid.${TOKEN}`, `${DEVICE}.short`, `${DEVICE}.${TOKEN}zz`, `${DEVICE}.${`a`.repeat(129)}`]) {
      expect((await handleDeviceHookDelivery(post(`{}`), hook, `x`, { store: known, relay: neverRelay })).status).toBe(404)
    }
    expect(rows).toHaveLength(0)
  })

  it(`503 offline when the relay is switched off (audited, no body)`, async () => {
    const { store, rows } = fakeStore()
    const res = await handleDeviceHookDelivery(post(`{"a":1}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay: null })
    expect(res.status).toBe(503)
    expect(await res.json()).toEqual({ ok: false, error: `offline` })
    expect(rows).toEqual([expect.objectContaining({ deviceId: DEVICE, tokenDigest: tokenDigest(TOKEN), bytes: 7, status: 503 })])
    expect(JSON.stringify(rows)).not.toContain(TOKEN)
  })

  it(`503 offline when the relay reports the device offline (the call is gone after)`, async () => {
    const { store } = fakeStore()
    let seen = ``
    const relay = async (callId: string): Promise<RelayHookOutcome> => {
      seen = callId
      return { delivered: false, reason: `device_offline` }
    }
    const res = await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay })
    expect(res.status).toBe(503)
    expect(await res.json()).toEqual({ ok: false, error: `offline` })
    expect(claimDeviceHook({ callId: seen, userId: USER, steerDeviceId: STEER })).toBeNull()
  })

  it(`delivered: the device claims through the claim, the body round-trips byte-exact, its status answers the sender`, async () => {
    const { store, rows } = fakeStore()
    const bytes = new Uint8Array([0, 1, 2, 250, 251, 255, 10, 13, 0x7b, 0x7d])
    let claimed: ReturnType<typeof claimDeviceHook> = null
    let relayedTo: RelayDevice | null = null
    const relay = async (callId: string, device: RelayDevice): Promise<RelayHookOutcome> => {
      relayedTo = device
      // Another member, another device: the same miss, and the call stays.
      expect(claimDeviceHook({ callId, userId: `user-2`, steerDeviceId: STEER })).toBeNull()
      expect(claimDeviceHook({ callId, userId: USER, steerDeviceId: `other-device` })).toBeNull()
      claimed = claimDeviceHook({ callId, userId: USER, steerDeviceId: STEER })
      // Once.
      expect(claimDeviceHook({ callId, userId: USER, steerDeviceId: STEER })).toBeNull()
      return { delivered: true, status: 202 }
    }
    const res = await handleDeviceHookDelivery(
      post(bytes, { "content-type": `application/json`, "X-Shopify-Hmac-Sha256": `sig==`, cookie: `secret`, authorization: `Bearer x` }),
      `${DEVICE}.${TOKEN}`,
      `shopify/orders-paid`,
      { store, relay }
    )
    expect(res.status).toBe(202)
    expect(await res.json()).toEqual({ ok: true })
    expect(relayedTo).toEqual({ userId: USER, deviceId: STEER })
    expect(claimed).not.toBeNull()
    expect(claimed!.path).toBe(`/hooks/${TOKEN}/shopify/orders-paid`)
    expect(claimed!.headers).toEqual([
      [`content-type`, `application/json`],
      [`x-shopify-hmac-sha256`, `sig==`],
    ])
    expect(new Uint8Array(Buffer.from(claimed!.body, `base64`))).toEqual(bytes)
    expect(rows).toEqual([expect.objectContaining({ bytes: bytes.byteLength, status: 202, code: null })])
  })

  it(`a device's error status answers the sender with its code`, async () => {
    const { store, rows } = fakeStore()
    const relay = async (): Promise<RelayHookOutcome> => ({ delivered: true, status: 401, code: `badSignature` })
    const res = await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay })
    expect(res.status).toBe(401)
    expect(await res.json()).toEqual({ ok: false, error: `badSignature` })
    expect(rows[0]).toMatchObject({ status: 401, code: `badSignature` })
  })

  it(`a claim after expiry misses`, async () => {
    const { store } = fakeStore()
    let late: ReturnType<typeof claimDeviceHook> = { path: ``, headers: [], body: `` }
    const relay = async (callId: string): Promise<RelayHookOutcome> => {
      late = claimDeviceHook({ callId, userId: USER, steerDeviceId: STEER }, Date.now() + DEVICE_HOOK.answerTimeoutMs + 1)
      return { delivered: false, reason: `no_answer` }
    }
    expect((await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay })).status).toBe(503)
    expect(late).toBeNull()
  })

  it(`429 rateLimited past callsPerMinute for (device, token)`, async () => {
    const { store, rows } = fakeStore()
    const relay = async (): Promise<RelayHookOutcome> => ({ delivered: true, status: 200 })
    for (let i = 0; i < DEVICE_HOOK.callsPerMinute; i++) {
      expect((await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay })).status).toBe(200)
    }
    const res = await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay: neverRelay })
    expect(res.status).toBe(429)
    expect(await res.json()).toEqual({ ok: false, error: `rateLimited` })
    // Another token on the same device has its own cap.
    const other = `f`.repeat(40)
    expect((await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${other}`, `x`, { store, relay })).status).toBe(200)
    // A minute later the window has passed.
    const later = () => new Date(Date.now() + 61_000)
    expect((await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay, now: later })).status).toBe(200)
    expect(rows).toHaveLength(DEVICE_HOOK.callsPerMinute + 2)
  })

  it(`429 rateLimited past newCallsPerMinute for the tokens a device took nothing for; one it took keeps going`, async () => {
    const { store, rows } = fakeStore()
    const start = Date.now() + 3_600_000
    const at = (ms: number) => () => new Date(start + ms)
    const relay = async (): Promise<RelayHookOutcome> => ({ delivered: true, status: 200 })
    const unknown = async (): Promise<RelayHookOutcome> => ({ delivered: true, status: 404, code: `unknown` })
    expect((await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay, now: at(0) })).status).toBe(200)
    const before = rows.length
    const other = (i: number) => i.toString(16).padStart(48, `0`)
    const answers = await Promise.all(Array.from({ length: 200 }, (_, i) => handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${other(i)}`, `x`, { store, relay: unknown, now: at(60_000) })))
    expect(answers.filter((res) => res.status === 404)).toHaveLength(DEVICE_HOOK.newCallsPerMinute)
    expect(answers.filter((res) => res.status === 429)).toHaveLength(200 - DEVICE_HOOK.newCallsPerMinute)
    expect(rows).toHaveLength(before + DEVICE_HOOK.newCallsPerMinute)
    expect((await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${TOKEN}`, `x`, { store, relay, now: at(60_000) })).status).toBe(200)
    // A minute later a new one gets through again.
    expect((await handleDeviceHookDelivery(post(`{}`), `${DEVICE}.${other(999)}`, `x`, { store, relay, now: at(121_000) })).status).toBe(200)
  })
})
