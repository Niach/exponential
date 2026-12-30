import { describe, expect, spyOn, test } from "bun:test"
import type { SteerTicketClaims } from "@exp/steer-ticket"
import { COMPACT_VERDICT_TIMEOUT_MS, HOOK_ANSWER_TIMEOUT_MS, Hub, type RelaySocket, TUNNEL_HIGH_WATER, UPSTREAM_ANSWER_TIMEOUT_MS } from "./hub"
import {
  CALL_ALIVE_MS,
  CALL_IDLE_TIMEOUT_MS,
  CALL_MAX_FRAME_BYTES,
  CALL_MAX_FRAMES_PER_SECOND,
  CALL_MAX_MS,
  CALL_RING_TIMEOUT_MS,
  CLOSE_SESSION_ENDED,
  CLOSE_TUNNEL_ENDED,
  CONTENT_FRAME_TYPES,
  clientFrame,
} from "./protocol"

class FakeSocket implements RelaySocket {
  sent: string[] = []
  /** NEW-55: binary frames (a call's audio). */
  binary: Uint8Array[] = []
  closed: { code?: number; reason?: string } | null = null
  buffered = 0
  /** EXP-1929: WebSocket pings sent. */
  pings = 0

  send(data: string) {
    this.sent.push(data)
  }
  sendBinary(data: Uint8Array) {
    this.binary.push(data)
  }
  close(code?: number, reason?: string) {
    this.closed = { code, reason }
  }
  bufferedAmount() {
    return this.buffered
  }
  ping() {
    this.pings += 1
  }

  frames(): { t: string; [k: string]: unknown }[] {
    return this.sent.map((d) => JSON.parse(d))
  }
  framesOf(t: string) {
    return this.frames().filter((f) => f.t === t)
  }
  lastFrame(t: string) {
    return this.framesOf(t).at(-1)
  }
}

function claims(overrides: Partial<SteerTicketClaims>): SteerTicketClaims {
  const now = Math.floor(Date.now() / 1000)
  return {
    sub: `user-1`,
    team: ``,
    role: `control`,
    iat: now,
    exp: now + 60,
    ...overrides,
  }
}

/** A device's control socket, announced as `deviceId` under `owner`. */
function connectDevice(hub: Hub, owner = `owner`, deviceId = `dev-1`) {
  const sock = new FakeSocket()
  hub.onOpen(sock, claims({ role: `control`, sub: owner }))
  hub.onMessage(sock, JSON.stringify({ t: `online`, deviceId }))
  return sock
}

/** Silences the hub's rate-limited warnings for one block. */
function quietly(fn: () => void) {
  const warn = spyOn(console, `warn`).mockImplementation(() => {})
  try {
    fn()
  } finally {
    warn.mockRestore()
  }
}

test(`#EXP-2161: a control ticket naming its device announces that one only`, () => {
  const hub = new Hub()
  const laptop = new FakeSocket()
  hub.onOpen(laptop, claims({}))
  hub.onMessage(laptop, JSON.stringify({ t: `online`, deviceId: `laptop` }))
  const space = new FakeSocket()
  hub.onOpen(space, claims({ deviceId: `space-1` }))
  hub.onMessage(space, JSON.stringify({ t: `online`, deviceId: `laptop` }))
  expect(laptop.closed).toBeNull()
  expect(hub.nudge(`user-1`, `laptop`)).toBe(true)
  expect(space.framesOf(`check_in`)).toEqual([])
  hub.onMessage(space, JSON.stringify({ t: `online`, deviceId: `space-1` }))
  expect(hub.nudge(`user-1`, `space-1`)).toBe(true)
  expect(space.framesOf(`check_in`)).toHaveLength(1)
})

describe(`device presence`, () => {
  test(`online registers, nudge routes, close evicts`, () => {
    const hub = new Hub()
    const desktop = new FakeSocket()
    hub.onOpen(desktop, claims({ role: `control`, sub: `owner` }))
    hub.onMessage(desktop, JSON.stringify({ t: `online`, deviceId: `dev-1` }))

    expect(hub.stats().devices).toBe(1)
    expect(hub.nudge(`owner`, `dev-1`)).toBe(true)
    expect(hub.nudge(`owner`, `dev-404`)).toBe(false)

    hub.onClose(desktop)
    expect(hub.stats().devices).toBe(0)
    expect(hub.nudge(`owner`, `dev-1`)).toBe(false)
  })

  test(`nudge delivers a check_in frame to the control socket (EXP-481)`, () => {
    const hub = new Hub()
    const desktop = new FakeSocket()
    hub.onOpen(desktop, claims({ role: `control`, sub: `owner` }))
    hub.onMessage(desktop, JSON.stringify({ t: `online`, deviceId: `dev-1` }))

    expect(hub.nudge(`owner`, `dev-1`)).toBe(true)
    expect(desktop.lastFrame(`check_in`)).toEqual({ t: `check_in` })

    // Offline device / wrong owner: not delivered, nothing sent anywhere.
    expect(hub.nudge(`owner`, `dev-404`)).toBe(false)
    expect(hub.nudge(`someone-else`, `dev-1`)).toBe(false)
    expect(desktop.framesOf(`check_in`)).toHaveLength(1)

    hub.onClose(desktop)
    expect(hub.nudge(`owner`, `dev-1`)).toBe(false)
  })

  // The schema stays non-strict: a `.strict()` object would fail the parse
  // on an unknown key, the frame would be dropped, and the device would be
  // unreachable.
  test(`an online frame with unknown keys still registers`, () => {
    const hub = new Hub()
    const desktop = new FakeSocket()
    hub.onOpen(desktop, claims({ role: `control`, sub: `owner` }))
    hub.onMessage(
      desktop,
      JSON.stringify({ t: `online`, deviceId: `dev-1`, someday: true })
    )

    expect(hub.stats().devices).toBe(1)
    expect(hub.nudge(`owner`, `dev-1`)).toBe(true)
  })

  test(`re-announcing a new deviceId on one socket evicts the previous entry (REV-11)`, () => {
    const hub = new Hub()
    const desktop = new FakeSocket()
    hub.onOpen(desktop, claims({ role: `control`, sub: `owner` }))
    // A hostile client streams online frames with fresh deviceIds on ONE
    // connection — each must replace, never accumulate.
    for (let i = 0; i < 1000; i++) {
      hub.onMessage(
        desktop,
        JSON.stringify({ t: `online`, deviceId: `dev-${i}` })
      )
    }
    expect(hub.nudge(`owner`, `dev-999`)).toBe(true)
    // The abandoned ids are gone, not ghosts routing into this socket.
    expect(hub.nudge(`owner`, `dev-0`)).toBe(false)
    expect(hub.stats().devices).toBe(1)

    hub.onClose(desktop)
    expect(hub.stats().devices).toBe(0)
  })

  test(`re-announce eviction never removes an entry another socket took over`, () => {
    const hub = new Hub()
    const first = new FakeSocket()
    hub.onOpen(first, claims({ role: `control`, sub: `owner` }))
    hub.onMessage(first, JSON.stringify({ t: `online`, deviceId: `dev-1` }))
    // A reconnect claims dev-1 (closes `first`), but `first`'s close hasn't
    // been processed yet when it re-announces a different id.
    const second = new FakeSocket()
    hub.onOpen(second, claims({ role: `control`, sub: `owner` }))
    hub.onMessage(second, JSON.stringify({ t: `online`, deviceId: `dev-1` }))
    hub.onMessage(first, JSON.stringify({ t: `online`, deviceId: `dev-2` }))

    // dev-1 still belongs to the second socket — the eviction only removes
    // entries the re-announcing conn itself owns.
    expect(hub.nudge(`owner`, `dev-1`)).toBe(true)
    expect(second.lastFrame(`check_in`)).toEqual({ t: `check_in` })
    hub.onClose(first)
    hub.onClose(second)
    expect(hub.stats().devices).toBe(0)
  })

  test(`same-device reconnect replaces the old socket`, () => {
    const hub = new Hub()
    const first = new FakeSocket()
    hub.onOpen(first, claims({ role: `control`, sub: `owner` }))
    hub.onMessage(first, JSON.stringify({ t: `online`, deviceId: `dev-1` }))
    const second = new FakeSocket()
    hub.onOpen(second, claims({ role: `control`, sub: `owner` }))
    hub.onMessage(second, JSON.stringify({ t: `online`, deviceId: `dev-1` }))

    expect(first.closed?.code).toBe(4002)
    expect(hub.stats().devices).toBe(1)
  })
})


// VAPP-43: kill, interrupt and compact name the DEVICE (owner + deviceId) and
// go down its CONTROL socket; there are no session rooms any more.
describe(`session control via the device's control socket`, () => {
  const device = { userId: `owner`, deviceId: `dev-1` }

  test(`kill and interrupt reach the named device's control socket`, () => {
    const hub = new Hub()
    const desktop = connectDevice(hub)
    const other = connectDevice(hub, `owner`, `dev-2`)

    expect(hub.killSession(`sess-1`, device)).toBe(true)
    expect(desktop.lastFrame(`kill`)).toEqual({ t: `kill`, sessionId: `sess-1` })
    // #EXP-2138: a delete's reason is passed on.
    expect(hub.killSession(`sess-1`, device, `deleted`)).toBe(true)
    expect(desktop.lastFrame(`kill`)).toEqual({ t: `kill`, sessionId: `sess-1`, reason: `deleted` })
    expect(hub.interruptSession(`sess-1`, device)).toBe(true)
    expect(desktop.lastFrame(`interrupt`)).toEqual({ t: `interrupt`, sessionId: `sess-1` })
    expect(other.frames()).toEqual([])

    // Not connected (another owner, another device, gone): not delivered.
    expect(hub.killSession(`sess-1`, { userId: `someone`, deviceId: `dev-1` })).toBe(false)
    expect(hub.interruptSession(`sess-1`, { userId: `owner`, deviceId: `dev-9` })).toBe(false)
    hub.onClose(desktop)
    expect(hub.killSession(`sess-1`, device)).toBe(false)
    hub.destroy()
  })

  test(`compact is relayed as one compact_request and answered by the device's verdict`, async () => {
    const hub = new Hub()
    const desktop = connectDevice(hub)
    const pending = hub.requestCompaction(`sess-1`, device, `the plan`)
    expect(desktop.lastFrame(`compact_request`)).toEqual({
      t: `compact_request`,
      sessionId: `sess-1`,
      keep: `the plan`,
    })
    // One ask per session in flight; another session is independent.
    expect(await hub.requestCompaction(`sess-1`, device)).toEqual({
      delivered: false,
      reason: `busy`,
    })
    hub.onMessage(
      desktop,
      JSON.stringify({ t: `compact_verdict`, sessionId: `sess-1`, accepted: true })
    )
    expect(await pending).toEqual({ delivered: true, accepted: true })
    expect(hub.counters().compactRequests).toBe(1)

    // Settled: a fresh ask goes out; no keep = no key.
    const refused = hub.requestCompaction(`sess-1`, device)
    expect(desktop.lastFrame(`compact_request`)).toEqual({
      t: `compact_request`,
      sessionId: `sess-1`,
    })
    hub.onMessage(
      desktop,
      JSON.stringify({
        t: `compact_verdict`,
        sessionId: `sess-1`,
        accepted: false,
        refusedBecause: `too_early`,
      })
    )
    expect(await refused).toEqual({
      delivered: true,
      accepted: false,
      refusedBecause: `too_early`,
    })
    hub.destroy()
  })

  test(`a device that is not connected reads device_offline`, async () => {
    const hub = new Hub()
    connectDevice(hub, `owner`, `dev-2`)
    expect(await hub.requestCompaction(`sess-1`, device)).toEqual({
      delivered: false,
      reason: `device_offline`,
    })
    hub.destroy()
  })

  test(`verdicts from another device, another owner or a non-control socket are ignored`, async () => {
    const hub = new Hub()
    const desktop = connectDevice(hub)
    const sibling = connectDevice(hub, `owner`, `dev-2`)
    const stranger = connectDevice(hub, `someone`, `dev-1`)
    const caller = new FakeSocket()
    hub.onOpen(caller, claims({ role: `caller`, sub: `owner` }))
    const unannounced = new FakeSocket()
    hub.onOpen(unannounced, claims({ role: `control`, sub: `owner` }))

    let settled: unknown = null
    const pending = hub.requestCompaction(`sess-1`, device).then((o) => (settled = o))
    const verdict = JSON.stringify({
      t: `compact_verdict`,
      sessionId: `sess-1`,
      accepted: true,
    })
    for (const sock of [sibling, stranger, caller, unannounced]) {
      hub.onMessage(sock, verdict)
    }
    await Promise.resolve()
    expect(settled).toBeNull()
    // A verdict for ANOTHER session from the right device settles nothing.
    hub.onMessage(
      desktop,
      JSON.stringify({ t: `compact_verdict`, sessionId: `sess-2`, accepted: true })
    )
    await Promise.resolve()
    expect(settled).toBeNull()
    hub.onMessage(desktop, verdict)
    await pending
    expect(settled).toEqual({ delivered: true, accepted: true })
    hub.destroy()
  })

  test(`the control socket closing settles the ask device_offline`, async () => {
    const hub = new Hub()
    const desktop = connectDevice(hub)
    const pending = hub.requestCompaction(`sess-1`, device)
    hub.onClose(desktop)
    expect(await pending).toEqual({ delivered: false, reason: `device_offline` })
    hub.destroy()
  })

  test(`a replaced control socket settles its ask; the new one may be asked again`, async () => {
    const hub = new Hub()
    const first = connectDevice(hub)
    const pending = hub.requestCompaction(`sess-1`, device)
    const second = connectDevice(hub)
    expect(first.closed?.code).toBe(4002)
    hub.onClose(first)
    expect(await pending).toEqual({ delivered: false, reason: `device_offline` })
    const again = hub.requestCompaction(`sess-1`, device)
    expect(second.lastFrame(`compact_request`)).toEqual({
      t: `compact_request`,
      sessionId: `sess-1`,
    })
    hub.onMessage(
      second,
      JSON.stringify({ t: `compact_verdict`, sessionId: `sess-1`, accepted: true })
    )
    expect(await again).toEqual({ delivered: true, accepted: true })
    hub.destroy()
  })

  test(`a host that never answers reads no_verdict after the timeout`, async () => {
    const hub = new Hub()
    connectDevice(hub)
    const realSetTimeout = globalThis.setTimeout
    let fire: (() => void) | null = null
    globalThis.setTimeout = ((fn: () => void, ms: number) => {
      if (ms === COMPACT_VERDICT_TIMEOUT_MS) {
        fire = fn
        return 0 as unknown as ReturnType<typeof setTimeout>
      }
      return realSetTimeout(fn, ms)
    }) as typeof setTimeout
    let pending: Promise<unknown>
    try {
      pending = hub.requestCompaction(`sess-1`, device)
    } finally {
      globalThis.setTimeout = realSetTimeout
    }
    expect(fire).not.toBeNull()
    fire!()
    expect(await pending!).toEqual({ delivered: false, reason: `no_verdict` })
    expect(hub.counters().compactVerdictTimeouts).toBe(1)
    hub.destroy()
  })
})

// VAPP-43: session content never crosses the relay. Every content frame type,
// from every socket role, is answered `content_refused` on that socket and
// goes nowhere else; a control socket stays registered.
describe(`content refusal (VAPP-43)`, () => {
  /** A representative frame per type: shaped like the real thing, so a
   *  refusal never depends on a parse failure. */
  function contentFrame(t: string): string {
    switch (t) {
      case `activity`:
        return JSON.stringify({ t, event: { kind: `narration`, text: `secret` }, seq: 0 })
      case `hello`:
        return JSON.stringify({ t, sessionId: `sess-1` })
      case `join`:
        return JSON.stringify({ t, channel: `activity` })
      case `input`:
        return JSON.stringify({ t, data: `rm -rf /\r` })
      case `answer`:
        return JSON.stringify({ t, questionId: `q-1`, keys: [`1`] })
      case `history_page`:
        return JSON.stringify({ t, requestId: `r-1`, beforeSeq: 10, limit: 5 })
      case `history_chunk`:
        return JSON.stringify({ t, sessionId: `sess-1`, requestId: `r-1`, events: [], seqs: [], done: true })
      default:
        return JSON.stringify({ t, sessionId: `sess-1`, id: `x`, value: `y` })
    }
  }

  test(`the refusal list is the old relay session protocol`, () => {
    for (const t of [`hello`, `join`, `input`, `answer`, `kill`, `interrupt`, `unqueue`, `set_config`, `set_mode`, `bye`, `activity`, `activity_reset`, `history_page`, `history_chunk`, `history_none`]) {
      expect(CONTENT_FRAME_TYPES as readonly string[]).toContain(t)
    }
    // None of them is a relay client frame any more.
    for (const t of CONTENT_FRAME_TYPES) {
      expect(clientFrame.safeParse(JSON.parse(contentFrame(t))).success).toBe(false)
    }
  })

  test(`every content frame from every role is refused and forwarded nowhere`, () => {
    quietly(() => {
      const hub = new Hub()
      // A full house: an online device, a paired call, and a second device.
      const desktop = connectDevice(hub, `owner`, `mint`)
      const bystander = connectDevice(hub, `owner`, `dev-2`)
      const caller = new FakeSocket()
      hub.onOpen(
        caller,
        claims({
          role: `caller`,
          sub: `owner`,
          callId: `call-1`,
          agentId: `agent-1`,
          deviceId: `mint`,
          deviceOwnerId: `owner`,
        })
      )
      const host = new FakeSocket()
      hub.onOpen(host, claims({ role: `call_host`, sub: `owner`, callId: `call-1`, deviceId: `mint` }))
      const all = [desktop, bystander, caller, host]
      const before = all.map((sock) => sock.sent.length)

      for (const sender of [desktop, caller, host]) {
        for (const t of CONTENT_FRAME_TYPES) {
          const sent = all.map((sock) => sock.sent.length)
          hub.onMessage(sender, contentFrame(t))
          for (const [i, sock] of all.entries()) {
            const added = sock.frames().slice(sent[i])
            if (sock === sender) {
              expect(added).toEqual([{ t: `error`, code: `content_refused` }])
            } else {
              expect(added).toEqual([])
            }
          }
        }
      }
      const perSender = CONTENT_FRAME_TYPES.length
      expect(desktop.sent.length - before[0]!).toBe(perSender)
      expect(bystander.sent.length).toBe(before[1]!)
      expect(hub.counters().contentFramesRefused).toBe(perSender * 3)
      // Nobody was closed, no binary moved, the call and presence stand.
      for (const sock of all) {
        expect(sock.closed).toBeNull()
        expect(sock.binary).toHaveLength(0)
      }
      expect(hub.stats().calls).toBe(1)
      expect(hub.nudge(`owner`, `mint`)).toBe(true)
      hub.destroy()
    })
  })

  test(`a refusal logs the role and the type, never the content`, () => {
    const hub = new Hub()
    const desktop = connectDevice(hub)
    const warn = spyOn(console, `warn`).mockImplementation(() => {})
    try {
      hub.onMessage(
        desktop,
        JSON.stringify({ t: `input`, data: `hunter2-password` })
      )
      const logged = warn.mock.calls.map((call) => call.join(` `)).join(`\n`)
      expect(logged).toContain(`t=input`)
      expect(logged).not.toContain(`hunter2`)
    } finally {
      warn.mockRestore()
    }
    hub.destroy()
  })

  test(`a stale publisher/viewer socket that reached the hub gets nothing`, () => {
    quietly(() => {
      const hub = new Hub()
      const desktop = connectDevice(hub)
      for (const role of [`publisher`, `viewer`]) {
        const sock = new FakeSocket()
        hub.onOpen(sock, claims({ role, sessionId: `sess-1` } as unknown as Partial<SteerTicketClaims>))
        hub.onMessage(sock, JSON.stringify({ t: `online`, deviceId: `dev-x` }))
        hub.onMessage(sock, JSON.stringify({ t: `compact_verdict`, sessionId: `sess-1`, accepted: true }))
        hub.onMessage(sock, JSON.stringify({ t: `join`, channel: `activity` }))
        expect(sock.frames()).toEqual([{ t: `error`, code: `content_refused` }])
      }
      expect(hub.stats().devices).toBe(1)
      expect(desktop.frames()).toEqual([])
      hub.destroy()
    })
  })
})

// VAPP-239: an app call routed to a device's upstream: only the id goes
// down; only the socket it went down may answer, sealed.
describe(`upstream calls via the device's control socket`, () => {
  const device = { userId: `owner`, deviceId: `dev-1` }

  test(`the call id goes down and the sealed answer comes back`, async () => {
    const hub = new Hub()
    const desktop = connectDevice(hub)
    const other = connectDevice(hub, `owner`, `dev-2`)
    const pending = hub.requestUpstreamCall(device, `call-1`)
    expect(desktop.lastFrame(`upstream_call`)).toEqual({ t: `upstream_call`, callId: `call-1` })
    expect(await hub.requestUpstreamCall(device, `call-1`)).toEqual({ delivered: false, reason: `busy` })
    // Another device's answer is dropped.
    hub.onMessage(other, JSON.stringify({ t: `upstream_answer`, callId: `call-1`, sealed: `forged` }))
    hub.onMessage(desktop, JSON.stringify({ t: `upstream_answer`, callId: `call-1`, sealed: `AQID` }))
    expect(await pending).toEqual({ delivered: true, sealed: `AQID` })
    expect(hub.counters().upstreamCalls).toBe(1)
    hub.destroy()
  })

  test(`offline, dropped and silent devices`, async () => {
    const hub = new Hub()
    expect(await hub.requestUpstreamCall(device, `call-1`)).toEqual({ delivered: false, reason: `device_offline` })
    const desktop = connectDevice(hub)
    const dropped = hub.requestUpstreamCall(device, `call-2`)
    hub.onClose(desktop)
    expect(await dropped).toEqual({ delivered: false, reason: `device_offline` })

    connectDevice(hub)
    expect(UPSTREAM_ANSWER_TIMEOUT_MS).toBe(25_000)
    const realSetTimeout = globalThis.setTimeout
    let fire: (() => void) | null = null
    globalThis.setTimeout = ((fn: () => void, ms: number) => {
      if (ms === UPSTREAM_ANSWER_TIMEOUT_MS) {
        fire = fn
        return 0 as unknown as ReturnType<typeof setTimeout>
      }
      return realSetTimeout(fn, ms)
    }) as typeof setTimeout
    let pending: Promise<unknown>
    try {
      pending = hub.requestUpstreamCall(device, `call-3`)
    } finally {
      globalThis.setTimeout = realSetTimeout
    }
    fire!()
    expect(await pending!).toEqual({ delivered: false, reason: `no_answer` })
    expect(hub.counters().upstreamTimeouts).toBe(1)
    hub.destroy()
  })
})

// #VAPP-325: an App Express webhook for a desktop: only the id goes down,
// only a status (and an error code) comes up; never a body.
describe(`webhook calls via the device's control socket`, () => {
  const device = { userId: `owner`, deviceId: `dev-1` }

  test(`the call id goes down and the status comes back`, async () => {
    const hub = new Hub()
    const desktop = connectDevice(hub)
    const pending = hub.requestHookCall(device, `hook-1`)
    expect(desktop.lastFrame(`hook_call`)).toEqual({ t: `hook_call`, callId: `hook-1` })
    hub.onMessage(desktop, JSON.stringify({ t: `hook_answer`, callId: `hook-1`, status: 401, code: `badSignature` }))
    expect(await pending).toEqual({ delivered: true, status: 401, code: `badSignature` })

    const ok = hub.requestHookCall(device, `hook-2`)
    hub.onMessage(desktop, JSON.stringify({ t: `hook_answer`, callId: `hook-2`, status: 200 }))
    expect(await ok).toEqual({ delivered: true, status: 200 })
    expect(hub.counters().hookCalls).toBe(2)
    // A hook answer is not a content frame.
    expect(hub.counters().contentFramesRefused).toBe(0)
    expect(desktop.frames().some((f) => f.t === `error`)).toBe(false)
    hub.destroy()
  })

  test(`a second call with the same id is busy`, async () => {
    const hub = new Hub()
    const desktop = connectDevice(hub)
    const pending = hub.requestHookCall(device, `hook-1`)
    expect(await hub.requestHookCall(device, `hook-1`)).toEqual({ delivered: false, reason: `busy` })
    hub.onMessage(desktop, JSON.stringify({ t: `hook_answer`, callId: `hook-1`, status: 202 }))
    expect(await pending).toEqual({ delivered: true, status: 202 })
    hub.destroy()
  })

  test(`another socket's answer and malformed answers are ignored`, async () => {
    const hub = new Hub()
    const desktop = connectDevice(hub)
    const other = connectDevice(hub, `owner`, `dev-2`)
    const stranger = connectDevice(hub, `intruder`, `dev-1`)
    let settled: unknown = null
    const pending = hub.requestHookCall(device, `hook-1`).then((o) => (settled = o))
    hub.onMessage(other, JSON.stringify({ t: `hook_answer`, callId: `hook-1`, status: 200 }))
    hub.onMessage(stranger, JSON.stringify({ t: `hook_answer`, callId: `hook-1`, status: 200 }))
    for (const bad of [
      { t: `hook_answer`, callId: `hook-1`, status: 99 },
      { t: `hook_answer`, callId: `hook-1`, status: 600 },
      { t: `hook_answer`, callId: `hook-1`, status: 200.5 },
      { t: `hook_answer`, callId: `hook-1`, status: `200` },
      { t: `hook_answer`, callId: `hook-1` },
      { t: `hook_answer`, callId: ``, status: 200 },
      { t: `hook_answer`, callId: `x`.repeat(65), status: 200 },
      { t: `hook_answer`, callId: `hook-1`, status: 200, code: `x`.repeat(65) },
    ]) {
      quietly(() => hub.onMessage(desktop, JSON.stringify(bad)))
    }
    await Promise.resolve()
    expect(settled).toBeNull()
    hub.onMessage(desktop, JSON.stringify({ t: `hook_answer`, callId: `hook-1`, status: 204 }))
    await pending
    expect(settled).toEqual({ delivered: true, status: 204 })
    hub.destroy()
  })

  test(`offline, dropped and silent devices`, async () => {
    const hub = new Hub()
    expect(await hub.requestHookCall(device, `hook-1`)).toEqual({ delivered: false, reason: `device_offline` })
    const desktop = connectDevice(hub)
    const dropped = hub.requestHookCall(device, `hook-2`)
    hub.onClose(desktop)
    expect(await dropped).toEqual({ delivered: false, reason: `device_offline` })

    connectDevice(hub)
    expect(HOOK_ANSWER_TIMEOUT_MS).toBe(25_000)
    const realSetTimeout = globalThis.setTimeout
    let fire: (() => void) | null = null
    globalThis.setTimeout = ((fn: () => void, ms: number) => {
      if (ms === HOOK_ANSWER_TIMEOUT_MS) {
        fire = fn
        return 0 as unknown as ReturnType<typeof setTimeout>
      }
      return realSetTimeout(fn, ms)
    }) as typeof setTimeout
    let pending: Promise<unknown>
    try {
      pending = hub.requestHookCall(device, `hook-3`)
    } finally {
      globalThis.setTimeout = realSetTimeout
    }
    fire!()
    expect(await pending!).toEqual({ delivered: false, reason: `no_answer` })
    expect(hub.counters().hookTimeouts).toBe(1)
    hub.destroy()
  })
})

describe(`stats counters (EXP-553)`, () => {
  test(`counters start at zero and track opens`, () => {
    const hub = new Hub()
    expect(hub.counters()).toEqual({
      connectionsAccepted: 0,
      contentFramesRefused: 0,
      compactRequests: 0,
      compactVerdictTimeouts: 0,
      upstreamCalls: 0,
      upstreamTimeouts: 0,
      hookCalls: 0,
      hookTimeouts: 0,
      callRings: 0,
      callDeviceOffline: 0,
      callBusy: 0,
      callNoAnswer: 0,
      callsExpired: 0,
      callsSealed: 0,
      callsLegacy: 0,
      callFramesForwarded: 0,
      callFramesDropped: 0,
      callFramesSkipped: 0,
      callPongs: 0,
      callReportsLost: 0,
      tunnelsOpened: 0,
      tunnelsRefused: 0,
      tunnelsOverflowed: 0,
      tunnelFramesUp: 0,
      tunnelFramesDown: 0,
    })
    expect(hub.stats()).toEqual({ connections: 0, devices: 0, calls: 0, tunnels: 0 })
    connectDevice(hub)
    connectDevice(hub, `owner`, `dev-2`)
    expect(hub.counters().connectionsAccepted).toBe(2)
    expect(hub.stats()).toEqual({ connections: 2, devices: 2, calls: 0, tunnels: 0 })
    hub.destroy()
  })
})

describe(`voice calls (NEW-55)`, () => {
  function onlineDevice(hub: Hub, owner = `owner`, deviceId = `mint`) {
    const sock = new FakeSocket()
    hub.onOpen(sock, claims({ role: `control`, sub: owner, team: `` }))
    hub.onMessage(sock, JSON.stringify({ t: `online`, deviceId }))
    return sock
  }
  function dial(
    hub: Hub,
    opts: { callId?: string; owner?: string; deviceId?: string; mode?: `call` | `turn`; phrase?: string } = {}
  ) {
    const sock = new FakeSocket()
    hub.onOpen(
      sock,
      claims({
        role: `caller`,
        sub: opts.owner ?? `owner`,
        team: ``,
        callId: opts.callId ?? `call-1`,
        agentId: `agent-1`,
        deviceId: opts.deviceId ?? `mint`,
        deviceOwnerId: opts.owner ?? `owner`,
        ...(opts.mode ? { mode: opts.mode } : {}),
        ...(opts.phrase ? { phrase: opts.phrase } : {}),
      })
    )
    return sock
  }
  function answer(hub: Hub, opts: { callId?: string; sub?: string; deviceId?: string } = {}) {
    const sock = new FakeSocket()
    hub.onOpen(
      sock,
      claims({
        role: `call_host`,
        sub: opts.sub ?? `owner`,
        team: ``,
        callId: opts.callId ?? `call-1`,
        deviceId: opts.deviceId ?? `mint`,
      })
    )
    return sock
  }
  function audio(kind: number, seq: number, bytes = 40) {
    const out = new Uint8Array(3 + bytes)
    out[0] = kind
    out[1] = (seq >> 8) & 0xff
    out[2] = seq & 0xff
    out.fill(0xab, 3)
    return out
  }
  function paired() {
    const hub = new Hub()
    const device = onlineDevice(hub)
    const caller = dial(hub)
    const host = answer(hub)
    return { hub, device, caller, host }
  }

  test(`a caller rings the voice device's control socket`, () => {
    const hub = new Hub()
    const device = onlineDevice(hub)
    const caller = dial(hub)
    expect(device.lastFrame(`call_ring`)).toEqual({
      t: `call_ring`,
      callId: `call-1`,
      agentId: `agent-1`,
    })
    expect(caller.closed).toBeNull()
    expect(hub.stats().calls).toBe(1)
    expect(hub.counters().callRings).toBe(1)
    hub.destroy()
  })

  // EXP-1859: a turn call's ring says its mode and phrase.
  test(`a turn call's ring carries its mode and phrase`, () => {
    const hub = new Hub()
    const device = onlineDevice(hub)
    dial(hub, { mode: `turn`, phrase: `Hey Studio` })
    expect(device.lastFrame(`call_ring`)).toEqual({
      t: `call_ring`,
      callId: `call-1`,
      agentId: `agent-1`,
      mode: `turn`,
      phrase: `Hey Studio`,
    })
    hub.destroy()
  })

  // `destroy()` retires every call (ring, length and idle timers alike), not
  // just the ones still ringing.
  test(`destroy drops every call with its timers`, () => {
    const { hub } = paired()
    expect(hub.stats().calls).toBe(1)
    hub.destroy()
    expect(hub.stats().calls).toBe(0)
  })

  test(`an offline voice device answers device_offline, terminally`, () => {
    const hub = new Hub()
    onlineDevice(hub, `owner`, `other-device`)
    const caller = dial(hub)
    expect(caller.frames()).toEqual([
      { t: `error`, code: `device_offline` },
      { t: `bye`, outcome: `device_offline` },
    ])
    expect(caller.closed).toEqual({
      code: CLOSE_SESSION_ENDED,
      reason: `device_offline`,
    })
    expect(hub.stats().calls).toBe(0)
    hub.destroy()
  })

  test(`the device is looked up under its owner, not another account`, () => {
    const hub = new Hub()
    onlineDevice(hub, `someone-else`, `mint`)
    const caller = dial(hub)
    expect(caller.lastFrame(`error`)).toMatchObject({ code: `device_offline` })
    hub.destroy()
  })

  test(`a second call to the same device is busy`, () => {
    const hub = new Hub()
    const device = onlineDevice(hub)
    dial(hub)
    const second = dial(hub, { callId: `call-2` })
    expect(second.frames()).toEqual([
      { t: `error`, code: `busy` },
      { t: `bye`, outcome: `busy` },
    ])
    expect(second.closed?.code).toBe(CLOSE_SESSION_ENDED)
    expect(device.framesOf(`call_ring`)).toHaveLength(1)
    // The refused socket closing does not touch the running call.
    hub.onClose(second)
    expect(hub.stats().calls).toBe(1)
    expect(hub.counters().callBusy).toBe(1)
    hub.destroy()
  })

  test(`no host within the ring timeout answers no_answer`, () => {
    const hub = new Hub()
    onlineDevice(hub)
    const timers: { fn: () => void; ms?: number }[] = []
    const realSetTimeout = globalThis.setTimeout
    globalThis.setTimeout = ((fn: () => void, ms?: number) => {
      timers.push({ fn, ms })
      return 0 as unknown as ReturnType<typeof setTimeout>
    }) as typeof setTimeout
    let caller: FakeSocket
    try {
      caller = dial(hub)
    } finally {
      globalThis.setTimeout = realSetTimeout
    }
    const ring = timers.find((t) => t.ms === CALL_RING_TIMEOUT_MS)
    expect(ring).toBeDefined()
    expect(CALL_RING_TIMEOUT_MS).toBe(10_000)
    ring!.fn()
    expect(caller.frames()).toEqual([
      { t: `error`, code: `no_answer` },
      { t: `bye`, outcome: `no_answer` },
    ])
    expect(caller.closed?.code).toBe(CLOSE_SESSION_ENDED)
    expect(hub.stats().calls).toBe(0)
    expect(hub.counters().callNoAnswer).toBe(1)
    // The device is free again.
    const again = dial(hub, { callId: `call-2` })
    expect(again.closed).toBeNull()
    hub.destroy()
  })

  // EXP-2110 (voice-call.json `record`).
  describe(`end reports`, () => {
    test(`a call that ended: who, why, counts; live before, kept until acknowledged`, () => {
      const { hub, caller, host } = paired()
      expect(hub.collectCallReports()).toMatchObject({ boot: hub.boot, ended: [], more: false, live: [{ callId: `call-1` }] })
      hub.onBinary(caller, audio(1, 0))
      hub.onBinary(caller, audio(1, 1))
      hub.onBinary(host, audio(2, 0))
      quietly(() => hub.onBinary(caller, audio(2, 2)))
      host.buffered = 1_000_000
      hub.onBinary(caller, audio(1, 3))
      hub.onMessage(host, JSON.stringify({ t: `call_event`, event: { t: `rang` } }))
      hub.onMessage(host, JSON.stringify({ t: `call_event`, event: { t: `ready` } }))
      hub.onMessage(caller, JSON.stringify({ t: `call_end` }))

      const first = hub.collectCallReports()
      expect(first.live).toEqual([])
      expect(first.ended).toHaveLength(1)
      const [end] = first.ended
      expect(end).toMatchObject({ seq: 1, callId: `call-1`, by: `caller`, reason: `hung_up`, framesUp: 3, framesDown: 1, framesDropped: 1, framesSkipped: 1 })
      for (const at of [end!.rangAt, end!.pairedAt, end!.answeredAt, end!.firstDownAt, end!.lastUpAt, end!.lastDownAt]) expect(typeof at).toBe(`number`)
      // A lost answer is sent again; another process's ack drops nothing.
      expect(hub.collectCallReports().ended).toEqual(first.ended)
      expect(hub.collectCallReports({ boot: `another`, seq: 9 }).ended).toEqual(first.ended)
      expect(hub.collectCallReports({ boot: hub.boot, seq: 1 }).ended).toEqual([])
      hub.destroy()
    })

    test(`a host that failed the call ended it, whoever closes first`, () => {
      const { hub, caller, host } = paired()
      hub.onMessage(host, JSON.stringify({ t: `call_event`, event: { t: `failed`, code: `unavailable` } }))
      hub.onClose(caller)
      expect(hub.collectCallReports().ended[0]).toMatchObject({ by: `host`, reason: `failed:unavailable` })
      hub.destroy()
    })

    test(`a dropped socket, and a reason that is no code`, () => {
      const a = paired()
      a.hub.onClose(a.host)
      expect(a.hub.collectCallReports().ended[0]).toMatchObject({ by: `host`, reason: `socket_closed` })
      a.hub.destroy()
      const b = paired()
      b.hub.onMessage(b.caller, JSON.stringify({ t: `call_end`, reason: `what I said on the phone` }))
      expect(b.hub.collectCallReports().ended[0]).toMatchObject({ by: `caller`, reason: `other` })
      b.hub.destroy()
    })

    test(`a refused ring is reported; a replay of a known call is not`, () => {
      const hub = new Hub()
      dial(hub)
      expect(hub.collectCallReports().ended).toMatchObject([{ callId: `call-1`, rangAt: null, by: `relay`, reason: `device_offline` }])
      onlineDevice(hub)
      dial(hub, { callId: `call-2` })
      dial(hub, { callId: `call-3` })
      dial(hub, { callId: `call-2` })
      expect(hub.collectCallReports().ended.map((end) => [end.callId, end.reason])).toEqual([
        [`call-1`, `device_offline`],
        [`call-3`, `busy`],
      ])
      hub.destroy()
    })
  })

  test(`the owner's host joins and both get call_ready`, () => {
    const { hub, caller, host } = paired()
    expect(caller.framesOf(`call_ready`)).toHaveLength(1)
    expect(host.frames()).toEqual([{ t: `call_ready` }])
    expect(host.closed).toBeNull()
    hub.destroy()
  })

  // NEW-55 review: the host ticket is bound to its device.
  test(`a host ticket for another device is refused`, () => {
    const hub = new Hub()
    onlineDevice(hub)
    const caller = dial(hub)
    const host = answer(hub, { deviceId: `other` })
    expect(host.frames()).toContainEqual({ t: `error`, code: `no_such_call` })
    expect(caller.framesOf(`call_ready`)).toHaveLength(0)
    hub.destroy()
  })

  test(`a socket may send at most CALL_MAX_FRAMES_PER_SECOND frames a second`, () => {
    const { hub, caller, host } = paired()
    const before = host.binary.length
    for (let seq = 0; seq < CALL_MAX_FRAMES_PER_SECOND + 20; seq += 1) hub.onBinary(caller, audio(1, seq))
    expect(host.binary.length - before).toBe(CALL_MAX_FRAMES_PER_SECOND)
    hub.destroy()
  })

  function pairedWithTimers() {
    const timeouts: { fn: () => void; ms: number }[] = []
    const intervals: { fn: () => void; ms: number }[] = []
    const [realTimeout, realInterval] = [globalThis.setTimeout, globalThis.setInterval]
    globalThis.setTimeout = ((fn: () => void, ms: number) => {
      timeouts.push({ fn, ms })
      return 0 as unknown as ReturnType<typeof setTimeout>
    }) as typeof setTimeout
    globalThis.setInterval = ((fn: () => void, ms: number) => {
      intervals.push({ fn, ms })
      return 0 as unknown as ReturnType<typeof setInterval>
    }) as typeof setInterval
    try {
      return { ...paired(), timeouts, intervals }
    } finally {
      globalThis.setTimeout = realTimeout
      globalThis.setInterval = realInterval
    }
  }

  test(`a paired call ends at CALL_MAX_MS with max_length`, () => {
    const { hub, caller, host, timeouts } = pairedWithTimers()
    const length = timeouts.find((t) => t.ms === CALL_MAX_MS)
    expect(length).toBeDefined()
    length!.fn()
    expect(caller.lastFrame(`call_end`)).toEqual({ t: `call_end`, reason: `max_length` })
    expect(host.lastFrame(`call_end`)).toEqual({ t: `call_end`, reason: `max_length` })
    expect(hub.stats().calls).toBe(0)
    expect(hub.counters().callsExpired).toBe(1)
    hub.destroy()
  })

  test(`a paired call with no frame for CALL_IDLE_TIMEOUT_MS ends with idle`, () => {
    const { hub, caller, host, intervals } = pairedWithTimers()
    const idle = intervals.find((t) => t.ms === CALL_ALIVE_MS)
    expect(idle).toBeDefined()
    const now = Date.now
    try {
      // A frame keeps it alive.
      hub.onBinary(caller, audio(1, 0))
      idle!.fn()
      expect(hub.stats().calls).toBe(1)
      Date.now = () => now() + CALL_IDLE_TIMEOUT_MS + 1
      idle!.fn()
    } finally {
      Date.now = now
    }
    expect(caller.lastFrame(`call_end`)).toEqual({ t: `call_end`, reason: `idle` })
    expect(host.closed?.code).toBe(CLOSE_SESSION_ENDED)
    expect(hub.stats().calls).toBe(0)
    hub.destroy()
  })

  /** EXP-1929: run the paired call's beat for `ms`, one tick per
   *  CALL_ALIVE_MS; `each` runs before every tick. */
  function beat(ms: number, each: () => void) {
    const { hub, caller, host, intervals } = pairedWithTimers()
    const alive = intervals.find((t) => t.ms === CALL_ALIVE_MS)
    expect(alive).toBeDefined()
    const now = Date.now
    const start = now()
    try {
      for (let at = CALL_ALIVE_MS; at <= ms && hub.stats().calls > 0; at += CALL_ALIVE_MS) {
        Date.now = () => start + at
        each.call({ hub, caller, host })
        alive!.fn()
      }
    } finally {
      Date.now = now
    }
    return { hub, caller, host }
  }

  // EXP-1929 (voice-phones-2): the caller's stream no longer hides a host
  // that vanished without a FIN.
  test(`a host that vanished is noticed while the caller streams`, () => {
    let seq = 0
    const { hub, caller, host } = beat(CALL_IDLE_TIMEOUT_MS + CALL_ALIVE_MS, function (this: { hub: Hub; caller: FakeSocket }) {
      this.hub.onBinary(this.caller, audio(1, seq++))
    })
    expect(caller.lastFrame(`call_end`)).toEqual({ t: `call_end`, reason: `idle` })
    expect(host.closed?.code).toBe(CLOSE_SESSION_ENDED)
    expect(hub.stats().calls).toBe(0)
    hub.destroy()
  })

  // EXP-1929: a listening host sends nothing, but answers the relay's ping:
  // alive. Both ends get `call_alive` and a ping every CALL_ALIVE_MS.
  test(`a silent host that answers the ping keeps the call`, () => {
    let seq = 0
    const { hub, caller, host } = beat(3 * CALL_IDLE_TIMEOUT_MS, function (this: { hub: Hub; caller: FakeSocket; host: FakeSocket }) {
      this.hub.onBinary(this.caller, audio(1, seq++))
      this.hub.onPong(this.host)
    })
    expect(hub.stats().calls).toBe(1)
    const beats = (3 * CALL_IDLE_TIMEOUT_MS) / CALL_ALIVE_MS
    for (const end of [caller, host]) {
      expect(end.framesOf(`call_alive`)).toHaveLength(beats)
      expect(end.pings).toBe(beats)
    }
    hub.destroy()
  })

  // #EXP-1935: the ticket rides in the URL; once its call rang, the same
  // ticket never rings the device again, live (busy) or ended.
  test(`a caller ticket whose call already rang is refused after the call ended`, () => {
    const hub = new Hub()
    const device = onlineDevice(hub)
    const caller = dial(hub)
    caller.close(1000, `hung up`)
    hub.onClose(caller)
    expect(hub.stats().calls).toBe(0)
    const replay = dial(hub)
    expect(replay.frames()).toEqual([
      { t: `error`, code: `no_such_call` },
      { t: `bye`, outcome: `no_such_call` },
    ])
    expect(replay.closed?.code).toBe(CLOSE_SESSION_ENDED)
    expect(device.framesOf(`call_ring`)).toHaveLength(1)
    expect(hub.stats().calls).toBe(0)
    // A new call (its own callId) rings as ever.
    const next = dial(hub, { callId: `call-2` })
    expect(next.closed).toBeNull()
    expect(device.framesOf(`call_ring`)).toHaveLength(2)
    hub.destroy()
  })

  test(`a host on another account is refused and the call keeps ringing`, () => {
    const hub = new Hub()
    onlineDevice(hub)
    const caller = dial(hub)
    const intruder = answer(hub, { sub: `attacker` })
    expect(intruder.frames()).toEqual([
      { t: `error`, code: `no_such_call` },
      { t: `bye`, outcome: `no_such_call` },
    ])
    expect(intruder.closed?.code).toBe(CLOSE_SESSION_ENDED)
    hub.onClose(intruder)
    expect(caller.framesOf(`call_ready`)).toHaveLength(0)
    expect(caller.closed).toBeNull()
    // The real host still gets in.
    const host = answer(hub)
    expect(host.frames()).toEqual([{ t: `call_ready` }])
    hub.destroy()
  })

  test(`a host for an unknown or already answered call is refused`, () => {
    const { hub } = paired()
    const late = answer(hub)
    expect(late.lastFrame(`error`)).toMatchObject({ code: `no_such_call` })
    const stray = answer(hub, { callId: `nope` })
    expect(stray.lastFrame(`error`)).toMatchObject({ code: `no_such_call` })
    hub.destroy()
  })

  test(`audio flows up caller → host and down host → caller, untouched`, () => {
    const { hub, caller, host } = paired()
    const up = audio(1, 7)
    hub.onBinary(caller, up)
    expect(host.binary).toEqual([up])
    const down = audio(2, 65535)
    hub.onBinary(host, down)
    expect(caller.binary).toEqual([down])
    expect(hub.counters().callFramesForwarded).toBe(2)
    hub.destroy()
  })

  test(`a wrong kind, an oversized or an empty frame is dropped`, () => {
    const { hub, caller, host } = paired()
    const warn = spyOn(console, `warn`).mockImplementation(() => {})
    try {
      hub.onBinary(caller, audio(2, 1)) // a caller may only send `up`
      hub.onBinary(host, audio(1, 1)) // a host may only send `down`
      hub.onBinary(caller, audio(1, 2, CALL_MAX_FRAME_BYTES)) // 3 + 1500 bytes
      hub.onBinary(caller, new Uint8Array([1, 0, 3])) // header only
      expect(host.binary).toHaveLength(0)
      expect(caller.binary).toHaveLength(0)
      // Exactly the limit passes.
      hub.onBinary(caller, audio(1, 3, CALL_MAX_FRAME_BYTES - 3))
      expect(host.binary).toHaveLength(1)
      expect(hub.counters().callFramesDropped).toBe(4)
      // Rate-limited: one warning per socket per window.
      expect(warn).toHaveBeenCalledTimes(2)
    } finally {
      warn.mockRestore()
    }
    hub.destroy()
  })

  test(`audio before the host joined goes nowhere`, () => {
    const hub = new Hub()
    onlineDevice(hub)
    const caller = dial(hub)
    hub.onBinary(caller, audio(1, 1))
    expect(hub.counters().callFramesDropped).toBe(1)
    hub.destroy()
  })

  test(`a saturated peer skips frames instead of queueing them`, () => {
    const { hub, caller, host } = paired()
    host.buffered = 64 * 1024
    hub.onBinary(caller, audio(1, 1))
    expect(host.binary).toHaveLength(0)
    expect(hub.counters().callFramesSkipped).toBe(1)
    host.buffered = 0
    hub.onBinary(caller, audio(1, 2))
    expect(host.binary).toHaveLength(1)
    hub.destroy()
  })

  test(`binary frames from every other role are still dropped`, () => {
    const hub = new Hub()
    const warn = spyOn(console, `warn`).mockImplementation(() => {})
    try {
      const device = onlineDevice(hub)
      for (const sock of [device]) hub.onBinary(sock, audio(1, 1))
      for (const sock of [device]) expect(sock.binary).toHaveLength(0)
      expect(hub.counters().callFramesForwarded).toBe(0)
    } finally {
      warn.mockRestore()
    }
    hub.destroy()
  })

  test(`call_mute goes to the host, call_event to the caller`, () => {
    const { hub, caller, host } = paired()
    hub.onMessage(caller, JSON.stringify({ t: `call_mute`, muted: true }))
    expect(host.lastFrame(`call_mute`)).toEqual({ t: `call_mute`, muted: true })
    const event = { t: `said`, text: `what is still open` }
    hub.onMessage(host, JSON.stringify({ t: `call_event`, event }))
    expect(caller.lastFrame(`call_event`)).toEqual({ t: `call_event`, event })
    // Wrong direction: a host cannot mute, a caller cannot send events.
    hub.onMessage(host, JSON.stringify({ t: `call_mute`, muted: false }))
    hub.onMessage(caller, JSON.stringify({ t: `call_event`, event }))
    expect(caller.framesOf(`call_mute`)).toHaveLength(0)
    expect(host.framesOf(`call_event`)).toHaveLength(0)
    hub.destroy()
  })

  test(`an oversized call_event is rejected`, () => {
    const { hub, caller, host } = paired()
    const warn = spyOn(console, `warn`).mockImplementation(() => {})
    try {
      const event = { t: `partial`, text: `x`.repeat(9 * 1024) }
      hub.onMessage(host, JSON.stringify({ t: `call_event`, event }))
      expect(caller.framesOf(`call_event`)).toHaveLength(0)
    } finally {
      warn.mockRestore()
    }
    hub.destroy()
  })

  test(`call_end reaches the peer and closes the room`, () => {
    const { hub, device, caller, host } = paired()
    hub.onMessage(caller, JSON.stringify({ t: `call_end`, reason: `hangup` }))
    expect(host.lastFrame(`call_end`)).toEqual({ t: `call_end`, reason: `hangup` })
    expect(host.closed?.code).toBe(CLOSE_SESSION_ENDED)
    expect(caller.closed?.code).toBe(CLOSE_SESSION_ENDED)
    expect(caller.framesOf(`call_end`)).toHaveLength(0)
    expect(hub.stats().calls).toBe(0)
    // The sockets' own closes afterwards are inert, and the device is free.
    hub.onClose(caller)
    hub.onClose(host)
    const next = dial(hub, { callId: `call-2` })
    expect(next.closed).toBeNull()
    expect(device.framesOf(`call_ring`)).toHaveLength(2)
    hub.destroy()
  })

  test(`#FEED-268 a call's log lines say who ended it and why, by its tag, never a frame`, () => {
    const info = spyOn(console, `info`).mockImplementation(() => {})
    try {
      const callId = `1a2b3c4d-0000-4000-8000-000000000001`
      const lines = () => info.mock.calls.map((call) => String(call[0])).filter((line) => line.startsWith(`[call `))
      // The caller's socket goes away mid-call.
      const hub = new Hub()
      onlineDevice(hub)
      const caller = dial(hub, { callId })
      const host = answer(hub, { callId })
      hub.onBinary(caller, audio(1, 0))
      hub.onBinary(host, audio(2, 0))
      hub.onClose(caller)
      expect(lines()[0]).toBe(`[call 1a2b3c4d] ring: sent to the device's control socket`)
      expect(lines()[1]).toMatch(/^\[call 1a2b3c4d\] paired: the host joined \d+ ms after the ring$/)
      expect(lines()[2]).toMatch(/^\[call 1a2b3c4d\] ended by=caller reason=socket_closed paired=\d+ ms lasted=\d+ ms sealed=false up=1 down=1 last_up=\d+ ms ago last_down=\d+ ms ago /)
      expect(lines().join(`\n`)).not.toContain(callId)
      hub.destroy()
      info.mockClear()
      // The host hangs up with End call; a second host is refused.
      const next = paired()
      next.hub.onMessage(next.host, JSON.stringify({ t: `call_end` }))
      expect(lines().at(-1)).toMatch(/^\[call call-1\] ended by=host reason=hung_up /)
      answer(next.hub)
      expect(lines().at(-1)).toBe(`[call call-1] refused call_host: no_such_call`)
      next.hub.destroy()
    } finally {
      info.mockRestore()
    }
  })

  test(`either socket closing ends the call for the other`, () => {
    const a = paired()
    a.hub.onClose(a.host)
    expect(a.caller.lastFrame(`call_end`)).toEqual({ t: `call_end`, reason: `dropped` })
    expect(a.caller.closed?.code).toBe(CLOSE_SESSION_ENDED)
    expect(a.hub.stats().calls).toBe(0)
    a.hub.destroy()

    const b = paired()
    b.hub.onClose(b.caller)
    expect(b.host.lastFrame(`call_end`)).toEqual({ t: `call_end`, reason: `dropped` })
    expect(b.host.closed?.code).toBe(CLOSE_SESSION_ENDED)
    expect(b.hub.stats().calls).toBe(0)
    b.hub.destroy()
  })

  test(`a ringing caller hanging up frees the device`, () => {
    const hub = new Hub()
    onlineDevice(hub)
    const caller = dial(hub)
    hub.onClose(caller)
    expect(hub.stats().calls).toBe(0)
    const host = answer(hub)
    expect(host.lastFrame(`error`)).toMatchObject({ code: `no_such_call` })
    hub.destroy()
  })

  test(`call frames from other roles do nothing`, () => {
    const hub = new Hub()
    const device = onlineDevice(hub)
    hub.onMessage(device, JSON.stringify({ t: `call_end` }))
    hub.onMessage(device, JSON.stringify({ t: `call_mute`, muted: true }))
    expect(device.closed).toBeNull()
    expect(device.frames()).toEqual([])
    hub.destroy()
  })
})

// #EXP-1525: the sealed relay tunnel, eNet's fallback carrier
// (fixtures/steer-enet.json `fallback`). The hub pairs a viewer's `tunnel`
// socket with the host's control socket and forwards opaque data.
describe(`sealed tunnels`, () => {
  function tunnelDevice(hub: Hub, opts: { tunnel?: boolean } = {}) {
    const sock = new FakeSocket()
    hub.onOpen(sock, claims({ role: `control`, sub: `host` }))
    hub.onMessage(sock, JSON.stringify({ t: `online`, deviceId: `dev-1`, ...(opts.tunnel === false ? {} : { tunnel: 1 }) }))
    return sock
  }
  function viewer(hub: Hub, overrides: Partial<SteerTicketClaims> = {}) {
    const sock = new FakeSocket()
    hub.onOpen(
      sock,
      claims({ role: `tunnel`, sub: `viewer`, team: `team`, sessionId: `s1`, deviceId: `dev-1`, deviceOwnerId: `host`, ...overrides })
    )
    return sock
  }

  test(`a tunnel opens on the host's control socket and forwards sealed data both ways`, () => {
    const hub = new Hub()
    const device = tunnelDevice(hub)
    const view = viewer(hub)
    const open = device.lastFrame(`tunnel_open`)!
    expect(open).toMatchObject({ sessionId: `s1`, userId: `viewer` })
    const tunnelId = open.tunnelId as string

    hub.onMessage(view, JSON.stringify({ t: `sealed`, data: `v1:1:up` }))
    expect(device.lastFrame(`tunnel_data`)).toEqual({ t: `tunnel_data`, tunnelId, data: `v1:1:up` })

    hub.onMessage(device, JSON.stringify({ t: `tunnel_data`, tunnelId, data: `v1:1:down` }))
    expect(view.lastFrame(`sealed`)).toEqual({ t: `sealed`, data: `v1:1:down` })
    expect(hub.stats().tunnels).toBe(1)
    expect(hub.counters()).toMatchObject({ tunnelsOpened: 1, tunnelFramesUp: 1, tunnelFramesDown: 1 })
  })

  test(`a sealed frame is never refused as content`, () => {
    const hub = new Hub()
    tunnelDevice(hub)
    const view = viewer(hub)
    hub.onMessage(view, JSON.stringify({ t: `sealed`, data: `x` }))
    expect(view.framesOf(`error`)).toEqual([])
  })

  test(`no device online: tunnel_error device_offline, closed`, () => {
    const hub = new Hub()
    const view = viewer(hub)
    expect(view.lastFrame(`tunnel_error`)).toEqual({ t: `tunnel_error`, code: `device_offline` })
    expect(view.closed?.code).toBe(CLOSE_TUNNEL_ENDED)
    expect(hub.counters().tunnelsRefused).toBe(1)
  })

  test(`an older device (no tunnel: 1): device_unsupported`, () => {
    const hub = new Hub()
    const device = tunnelDevice(hub, { tunnel: false })
    const view = viewer(hub)
    expect(view.lastFrame(`tunnel_error`)).toEqual({ t: `tunnel_error`, code: `device_unsupported` })
    expect(device.framesOf(`tunnel_open`)).toEqual([])
  })

  test(`the tunnel goes to the host account's device, never the viewer's own device of that id`, () => {
    const hub = new Hub()
    const own = new FakeSocket()
    hub.onOpen(own, claims({ role: `control`, sub: `viewer` }))
    hub.onMessage(own, JSON.stringify({ t: `online`, deviceId: `dev-1`, tunnel: 1 }))
    const view = viewer(hub)
    expect(own.framesOf(`tunnel_open`)).toEqual([])
    expect(view.lastFrame(`tunnel_error`)?.code).toBe(`device_offline`)
  })

  test(`another control socket cannot write into or close someone else's tunnel`, () => {
    const hub = new Hub()
    const device = tunnelDevice(hub)
    const view = viewer(hub)
    const tunnelId = device.lastFrame(`tunnel_open`)!.tunnelId as string
    const intruder = connectDevice(hub, `mallory`, `dev-9`)
    hub.onMessage(intruder, JSON.stringify({ t: `tunnel_data`, tunnelId, data: `forged` }))
    hub.onMessage(intruder, JSON.stringify({ t: `tunnel_close`, tunnelId }))
    expect(view.framesOf(`sealed`)).toEqual([])
    expect(view.closed).toBeNull()
  })

  test(`a viewer socket cannot send device frames`, () => {
    const hub = new Hub()
    const device = tunnelDevice(hub)
    const view = viewer(hub)
    const tunnelId = device.lastFrame(`tunnel_open`)!.tunnelId as string
    hub.onMessage(view, JSON.stringify({ t: `tunnel_data`, tunnelId, data: `loop` }))
    expect(view.framesOf(`sealed`)).toEqual([])
  })

  test(`the viewer leaving tells the device`, () => {
    const hub = new Hub()
    const device = tunnelDevice(hub)
    const view = viewer(hub)
    const tunnelId = device.lastFrame(`tunnel_open`)!.tunnelId as string
    hub.onClose(view)
    expect(device.lastFrame(`tunnel_close`)).toEqual({ t: `tunnel_close`, tunnelId })
    expect(hub.stats().tunnels).toBe(0)
  })

  test(`the device closing a tunnel closes the viewer`, () => {
    const hub = new Hub()
    const device = tunnelDevice(hub)
    const view = viewer(hub)
    const tunnelId = device.lastFrame(`tunnel_open`)!.tunnelId as string
    hub.onMessage(device, JSON.stringify({ t: `tunnel_close`, tunnelId }))
    expect(view.closed?.code).toBe(CLOSE_TUNNEL_ENDED)
    expect(hub.stats().tunnels).toBe(0)
  })

  test(`the device going away ends every tunnel it served`, () => {
    const hub = new Hub()
    const device = tunnelDevice(hub)
    const a = viewer(hub)
    const b = viewer(hub)
    hub.onClose(device)
    expect(a.closed?.code).toBe(CLOSE_TUNNEL_ENDED)
    expect(b.closed?.code).toBe(CLOSE_TUNNEL_ENDED)
    expect(hub.stats().tunnels).toBe(0)
  })

  test(`a replaced control socket ends the old socket's tunnels`, () => {
    const hub = new Hub()
    const first = tunnelDevice(hub)
    const view = viewer(hub)
    tunnelDevice(hub)
    hub.onClose(first)
    expect(view.closed?.code).toBe(CLOSE_TUNNEL_ENDED)
  })

  test(`a viewer too far behind is cut, and the device told`, () => {
    const hub = new Hub()
    const device = tunnelDevice(hub)
    const view = viewer(hub)
    const tunnelId = device.lastFrame(`tunnel_open`)!.tunnelId as string
    view.buffered = TUNNEL_HIGH_WATER + 1
    hub.onMessage(device, JSON.stringify({ t: `tunnel_data`, tunnelId, data: `big` }))
    expect(view.framesOf(`sealed`)).toEqual([])
    expect(view.closed?.reason).toBe(`overflow`)
    expect(device.lastFrame(`tunnel_close`)).toEqual({ t: `tunnel_close`, tunnelId })
    expect(hub.counters().tunnelsOverflowed).toBe(1)
  })

  test(`each viewer gets its own tunnel id`, () => {
    const hub = new Hub()
    const device = tunnelDevice(hub)
    viewer(hub)
    viewer(hub)
    const ids = device.framesOf(`tunnel_open`).map((f) => f.tunnelId)
    expect(new Set(ids).size).toBe(2)
  })
})

describe(`ending an account's sockets`, () => {
  const now = () => Math.floor(Date.now() / 1000)
  function setup() {
    const hub = new Hub()
    const device = new FakeSocket()
    hub.onOpen(device, claims({ sub: `host` }))
    hub.onMessage(device, JSON.stringify({ t: `online`, deviceId: `dev-1`, tunnel: 1 }))
    const tunnel = (team: string, sub = `viewer`, iat = now()) => {
      const sock = new FakeSocket()
      hub.onOpen(sock, claims({ role: `tunnel`, sub, team, iat, sessionId: `s-${team}`, deviceId: `dev-1`, deviceOwnerId: `host` }))
      return sock
    }
    return { hub, device, tunnel }
  }

  test(`with a team: that person's tunnels to it, on both ends, nothing else`, () => {
    const { hub, device, tunnel } = setup()
    const own = connectDevice(hub, `viewer`, `laptop`)
    const [left, other, mate] = [tunnel(`a`), tunnel(`b`), tunnel(`a`, `mate`)]
    const tunnelId = device.framesOf(`tunnel_open`)[0]!.tunnelId
    expect(hub.disconnect({ userId: `viewer`, teamId: `a`, issuedBy: now() })).toBe(1)
    expect(left.closed).not.toBeNull()
    expect(device.framesOf(`tunnel_close`)).toEqual([{ t: `tunnel_close`, tunnelId }])
    for (const sock of [other, mate, own, device]) expect(sock.closed).toBeNull()
    expect(hub.stats().tunnels).toBe(2)
  })

  test(`an older ticket opens nothing any more, a newer one does`, () => {
    const { hub, tunnel } = setup()
    hub.disconnect({ userId: `viewer`, teamId: `a`, issuedBy: now() })
    expect(tunnel(`a`).closed).not.toBeNull()
    expect(tunnel(`b`).closed).toBeNull()
    expect(tunnel(`a`, `viewer`, now() + 1).closed).toBeNull()
    // A late, older ask takes nothing back.
    hub.disconnect({ userId: `viewer`, teamId: `a`, issuedBy: now() - 30 })
    expect(tunnel(`a`).closed).not.toBeNull()
  })

  test(`without a team: every socket of the account, its presence too`, () => {
    const { hub, device, tunnel } = setup()
    const [first, second] = [connectDevice(hub, `viewer`, `laptop`), connectDevice(hub, `viewer`, `studio`)]
    const view = tunnel(`a`)
    expect(hub.disconnect({ userId: `viewer`, issuedBy: now() })).toBe(3)
    for (const sock of [first, second, view]) expect(sock.closed).not.toBeNull()
    expect(device.closed).toBeNull()
    const late = new FakeSocket()
    hub.onOpen(late, claims({ sub: `viewer` }))
    hub.onMessage(late, JSON.stringify({ t: `online`, deviceId: `laptop` }))
    expect(late.closed).not.toBeNull()
    expect(late.framesOf(`check_in`)).toEqual([])
  })

  test(`a device's own socket ends the tunnels it served`, () => {
    const { hub, device, tunnel } = setup()
    const view = tunnel(`a`)
    hub.disconnect({ userId: `host`, issuedBy: now() })
    hub.onClose(device)
    expect(view.closed).not.toBeNull()
    expect(hub.stats().tunnels).toBe(0)
  })
})
