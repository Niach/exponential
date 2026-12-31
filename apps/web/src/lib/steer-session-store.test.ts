import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import {
  acquireSteerSession,
  createSteerSessionStore,
  mergeHeldIntoDraft,
  disposeAllSteerSessions,
  REPLAY_MAX_MS,
  REPLAY_QUIET_MS,
  type SteerSessionStore,
} from "@/lib/steer-session-store"
import {
  COMPACTION_TIMEOUT_MS,
  FEED_BYTE_CAP,
  isSubagentScoped,
} from "@/lib/agent-feed"
import { MAX_STEER_ATTACHMENTS } from "@/lib/steer-image-message"
import enetFixture from "@exp/domain-contract/fixtures/steer-enet.json"
import {
  encodeSteerEnvelope,
  parseSteerEnvelope,
  STEER_ENET_LOST_GRACE_MS,
  STEER_ENET_STALE_MS,
  steerShowConnectionLost,
  type SteerFrame,
} from "@exp/domain-contract/steer-enet"
import { CLOSE_ENET_LOST, openEnetSteer, type SteerCarrier } from "@/lib/enet/steer-enet-viewer"

// The store never reaches the real client in tests — every store gets fake
// deps — but the module imports it at load, so keep the import inert.
vi.mock(`@/lib/trpc-client`, () => ({ trpc: {} }))

// EXP-621: the per-session steer connection store — the socket, feed and
// composer draft all outlive the view. These tests drive it with a fake
// feed socket (the injected `openFeed` seam) and fake timers.

class FakeSocket {
  readyState = 0 // CONNECTING
  sent: string[] = []
  closed = false
  onopen: (() => void) | null = null
  onmessage: ((event: { data: unknown }) => void) | null = null
  onclose: ((event: { code: number }) => void) | null = null

  send(data: string) {
    this.sent.push(data)
  }
  close() {
    this.closed = true
  }

  // Test drivers
  open() {
    this.readyState = WebSocket.OPEN
    this.onopen?.()
  }
  /** EXP-783: every publisher numbers its activity frames and every device
   *  names the span its replay covered, so the fake feed does too — a test
   *  that cares about the numbers passes them and the counter follows along,
   *  everything else gets a plain 0-based run. */
  private nextSeq = 0
  frame(frame: object) {
    const f = frame as {
      t?: string
      seq?: number
      firstSeq?: number
      lastSeq?: number
    }
    let out: object = frame
    if (f.t === `activity`) {
      const seq = f.seq ?? this.nextSeq
      this.nextSeq = Math.max(this.nextSeq, seq + 1)
      out = { ...f, seq }
    } else if (f.t === `activity_synced`) {
      // Defaults FIRST: an explicit span in the test wins.
      out = { firstSeq: 0, lastSeq: Math.max(0, this.nextSeq - 1), ...f }
    }
    this.onmessage?.({ data: JSON.stringify(out) })
  }
  serverClose(code = 1006) {
    this.readyState = WebSocket.CLOSED
    this.onclose?.({ code })
  }
}

function makeStore(overrides?: {
  /** VAPP-43: false = eNet gives no feed (no endpoint, no node, refused). */
  feed?: () => boolean
}) {
  const sockets: FakeSocket[] = []
  const disposed = { current: false }
  const store = createSteerSessionStore(
    `session-1`,
    {
      openFeed: async () => {
        if (overrides?.feed && !overrides.feed()) return null
        const socket = new FakeSocket()
        sockets.push(socket)
        return socket as unknown as WebSocket
      },
    },
    () => {
      disposed.current = true
    }
  )
  return { store, sockets, disposed }
}

/** Connect and drive the newest socket to a joined, live state — the device
 *  answers a join with `activity_reset` + (an empty) replay + the
 *  `activity_synced` marker (EXP-656). */
async function goLive(store: SteerSessionStore, sockets: FakeSocket[]) {
  store.connect()
  await vi.advanceTimersByTimeAsync(0)
  const socket = sockets[sockets.length - 1]
  socket.open()
  socket.frame({ t: `activity_reset` })
  socket.frame({ t: `activity_synced` })
  await vi.advanceTimersByTimeAsync(100)
  return socket
}

/** EXP-1487 (steer-enet.json LOST BANNER): drop the live feed, then fail
 *  every redial (each past the 30s backoff cap) until "Connection lost". */
async function dropUntilLost(store: SteerSessionStore, sockets: FakeSocket[], code = 1006) {
  sockets[sockets.length - 1].serverClose(code)
  while (store.getSnapshot().phase.kind === `live`) {
    const dialed = sockets.length
    await vi.advanceTimersByTimeAsync(30_100)
    expect(sockets).toHaveLength(dialed + 1)
    sockets[sockets.length - 1].serverClose(code)
  }
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal(`URL`, {
    ...URL,
    createObjectURL: vi.fn(() => `blob:${Math.random()}`),
    revokeObjectURL: vi.fn(),
  })
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe(`connection lifecycle`, () => {
  it(`dials on connect, joins the activity channel, goes live on the reset frame`, async () => {
    const { store, sockets } = makeStore()
    store.connect()
    expect(store.getSnapshot().phase.kind).toBe(`connecting`)
    await vi.advanceTimersByTimeAsync(0)
    const socket = sockets[0]
    socket.open()
    expect(socket.sent[0]).toBe(
      JSON.stringify({ t: `join`, channel: `activity` })
    )
    socket.frame({ t: `activity_reset` })
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    store.dispose()
  })

  it(`connect is idempotent — a live store never re-dials`, async () => {
    const { store, sockets } = makeStore()
    await goLive(store, sockets)
    store.connect()
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(1)
    store.dispose()
  })

  // EXP-783: a run far past the OLD 2000-event cap keeps every event — the
  // renderer windows, the store does not truncate.
  it(`applies activity frames and keeps the whole run`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    for (let i = 0; i < 5_000; i++) {
      socket.frame({
        t: `activity`,
        event: { kind: `narration`, text: `line ${i}` },
      })
    }
    await vi.advanceTimersByTimeAsync(1_000)
    const { feed } = store.getSnapshot()
    expect(feed).toHaveLength(5_000)
    expect(feed[0]).toMatchObject({ text: `line 0` })
    expect(feed[feed.length - 1]).toMatchObject({ text: `line 4999` })
    store.dispose()
  })

  // …bounded by BYTES instead: the oldest go, the newest always survives.
  it(`evicts the oldest rows once the byte budget is passed`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    const chunk = `x`.repeat(64 * 1024)
    for (let i = 0; i < 400; i++) {
      socket.frame({
        t: `activity`,
        event: { kind: `narration`, text: `${i}${chunk}` },
      })
    }
    await vi.advanceTimersByTimeAsync(1_000)
    const { feed } = store.getSnapshot()
    // 400 × 64 KiB is 25 MiB, past the 16 MiB budget.
    expect(feed.length).toBeLessThan(400)
    expect(feed.length).toBeGreaterThan(0)
    const bytes = feed.reduce(
      (sum, item) => sum + ((item as { text?: string }).text?.length ?? 0),
      0
    )
    expect(bytes).toBeLessThanOrEqual(FEED_BYTE_CAP)
    expect(feed[feed.length - 1]).toMatchObject({ text: `399${chunk}` })
    store.dispose()
  })

  // EXP-783: a replay that names its span keeps the pages the reader had
  // already scrolled back to load.
  it(`a replay that names its span keeps the prefix below it`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    for (let seq = 0; seq < 6; seq++) {
      socket.frame({
        t: `activity`,
        event: { kind: `narration`, text: `line ${seq}` },
        seq,
      })
    }
    await vi.advanceTimersByTimeAsync(1_000)
    const firstIds = store.getSnapshot().feed.slice(0, 3).map((item) => item.id)

    // The relay's log only reaches back to seq 3.
    socket.frame({ t: `activity_reset` })
    for (let seq = 3; seq < 8; seq++) {
      socket.frame({
        t: `activity`,
        event: { kind: `narration`, text: `line ${seq}` },
        seq,
      })
    }
    socket.frame({ t: `activity_synced`, firstSeq: 3, lastSeq: 7, truncated: true })
    await vi.advanceTimersByTimeAsync(1_000)

    const { feed, canLoadEarlier } = store.getSnapshot()
    expect(feed.map((item) => (item as { text: string }).text)).toEqual([
      `line 0`,
      `line 1`,
      `line 2`,
      `line 3`,
      `line 4`,
      `line 5`,
      `line 6`,
      `line 7`,
    ])
    // The retained rows kept their React keys, so nothing the reader had open
    // moved, and the ids stay strictly increasing across the seam.
    expect(feed.slice(0, 3).map((item) => item.id)).toEqual(firstIds)
    expect(feed.every((item, ix) => ix === 0 || feed[ix - 1].id < item.id)).toBe(true)
    // The relay said its log is a tail, so there is older transcript to ask
    // the device for.
    expect(canLoadEarlier).toBe(true)
    store.dispose()
  })

  // EXP-783: an older page lands in FRONT, and a re-asked page cannot double
  // the transcript.
  it(`loadEarlier prepends a history page exactly once`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    for (let seq = 5; seq < 8; seq++) {
      socket.frame({
        t: `activity`,
        event: { kind: `narration`, text: `line ${seq}` },
        seq,
      })
    }
    socket.frame({ t: `activity_synced`, firstSeq: 5, lastSeq: 7, truncated: true })
    await vi.advanceTimersByTimeAsync(1_000)

    expect(store.loadEarlier()).toBe(true)
    const ask = socket.sent
      .map((raw) => JSON.parse(raw))
      .find((frame) => frame.t === `history_page`)
    expect(ask).toMatchObject({ beforeSeq: 5, limit: 200 })

    const page = {
      t: `history_chunk` as const,
      requestId: ask.requestId,
      events: [2, 3, 4].map((seq) => ({
        kind: `narration` as const,
        text: `line ${seq}`,
      })),
      seqs: [2, 3, 4],
      done: true,
    }
    socket.frame(page)
    await vi.advanceTimersByTimeAsync(1_000)
    expect(
      store.getSnapshot().feed.map((item) => (item as { text: string }).text)
    ).toEqual([`line 2`, `line 3`, `line 4`, `line 5`, `line 6`, `line 7`])
    const feed = store.getSnapshot().feed
    expect(feed.every((item, ix) => ix === 0 || feed[ix - 1].id < item.id)).toBe(true)

    // The request is retired — a duplicate chunk for it changes nothing.
    socket.frame(page)
    await vi.advanceTimersByTimeAsync(1_000)
    expect(store.getSnapshot().feed).toHaveLength(6)
    store.dispose()
  })

  it(`an empty replay (activity_reset + activity_synced) clears the retained feed`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `hi` } })
    await vi.advanceTimersByTimeAsync(1_000)
    expect(store.getSnapshot().feed).toHaveLength(1)
    socket.frame({ t: `activity_reset` })
    // A room with nothing to replay names the empty span at zero, so nothing
    // on screen can be proved older than it: the feed swaps whole.
    socket.frame({ t: `activity_synced`, firstSeq: 0, lastSeq: 0 })
    await vi.advanceTimersByTimeAsync(1_000)
    expect(store.getSnapshot().feed).toHaveLength(0)
    store.dispose()
  })

  it(`bye ends the session`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `bye`, outcome: `ended` })
    socket.serverClose(4001)
    expect(store.getSnapshot().phase.kind).toBe(`ended`)
    store.dispose()
  })

  // EXP-772: the ACP coalescer flushes one assistant message as several
  // narration events sharing a `messageId`.
  it(`merges narration fragments that share a messageId`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    const fragment = (text: string, messageId?: string) => ({
      t: `activity`,
      event: { kind: `narration`, text, messageId },
    })
    socket.frame(fragment(`Looking`, `m1`))
    socket.frame(fragment(` at the code.`, `m1`))
    socket.frame(fragment(`Next message.`, `m2`))
    // No id at all (an older publisher): its own row, always.
    socket.frame(fragment(`Legacy line.`))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed.map((item) => (item as { text: string }).text)).toEqual([
      `Looking at the code.`,
      `Next message.`,
      `Legacy line.`,
    ])
    // A tool row in between ends the bubble — the fragment opens a new one.
    socket.frame({ t: `activity`, event: { kind: `tool`, name: `Read` } })
    socket.frame(fragment(` more`, `m2`))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toHaveLength(5)
    store.dispose()
  })

  // EXP-846: the look-back. A subagent spawned inside one assistant message
  // interleaves ITS rows between that message's flushes — the wire shape is
  // fragment, subagent tool call, its update, fragment. The bubble is one row.
  it(`merges narration fragments across a subagent's rows`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `narration`, text: `Reading`, messageId: `m1` },
    })
    socket.frame({
      t: `activity`,
      event: { kind: `tool`, name: `Grep`, id: `call-1`, subagentId: `sub-1` },
    })
    socket.frame({
      t: `activity`,
      event: { kind: `tool_update`, id: `call-1`, status: `completed` },
    })
    socket.frame({
      t: `activity`,
      event: { kind: `narration`, text: ` the code.`, messageId: `m1` },
    })
    await vi.advanceTimersByTimeAsync(100)
    const feed = store.getSnapshot().feed
    expect(feed).toHaveLength(2)
    expect(feed[0]).toMatchObject({
      kind: `narration`,
      text: `Reading the code.`,
      messageId: `m1`,
    })
    expect(feed[1]).toMatchObject({
      kind: `tool`,
      name: `Grep`,
      subagentId: `sub-1`,
      settled: true,
    })
    store.dispose()
  })

  // VAPP-43: an ended run's transcript lives on the DEVICE, which serves its
  // stored journal over eNet: reset, replay, synced, then `bye {history}`.
  it(`a stored replay of an ended row ends with the plain ended caption`, async () => {
    const { store, sockets } = makeStore()
    store.noteSessionStatus(`ended`)
    store.noteDeviceLabel(`buildbox`)
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    const socket = sockets[0]
    socket.open()
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `did it` } })
    socket.frame({ t: `activity_synced` })
    socket.frame({ t: `bye`, outcome: `history` })
    socket.serverClose(1000)
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().phase).toEqual({ kind: `ended`, detail: undefined })
    // The transcript stays on screen, read-only.
    expect(store.getSnapshot().feed).toHaveLength(1)
    expect(store.getSnapshot().connected).toBe(false)
    await vi.advanceTimersByTimeAsync(60_000)
    expect(sockets).toHaveLength(1)
    store.dispose()
  })

  // #EDE-96 (steer-enet.json SEARCH): the store asks the device and resolves
  // the ask with ITS answer only; a newer ask supersedes the older one.
  it(`a search goes to the device and resolves with its answer`, async () => {
    const { store, sockets } = makeStore()
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    const socket = sockets[0]
    socket.open()
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity_synced`, firstSeq: 0, lastSeq: 0 })
    await vi.advanceTimersByTimeAsync(100)
    socket.sent.length = 0
    const first = store.search(`old`)
    const second = store.search(`login`, 40)
    expect(await first).toBeNull()
    expect(socket.sent.map((raw) => JSON.parse(raw))).toEqual([
      { t: `search`, requestId: `s1`, query: `old`, limit: 50 },
      { t: `search`, requestId: `s2`, query: `login`, beforeSeq: 40, limit: 50 },
    ])
    socket.frame({ t: `search_result`, requestId: `s1`, hits: [], done: true, scannedToSeq: 0 })
    socket.frame({
      t: `search_result`,
      requestId: `s2`,
      hits: [
        { seq: 12, kind: `narration`, snippet: `the Login form`, matchStart: 4, matchLen: 5 },
        { seq: 9, kind: `from_the_future`, snippet: `login`, matchStart: 0, matchLen: 5 },
      ],
      done: false,
      scannedToSeq: 9,
    })
    expect(await second).toEqual({
      hits: [{ seq: 12, kind: `narration`, snippet: `the Login form`, matchStart: 4, matchLen: 5 }],
      done: false,
      scannedToSeq: 9,
    })
    store.dispose()
    expect(await store.search(`x`)).toBeNull()
  })

  // VAPP-43: an idle row (its run went away between turns): the device
  // serves the journal and keeps the viewer joined for the publisher's
  // takeover, which lands on the same feed as a fresh replay.
  it(`a stored replay of an idle row stays joined and pageable`, async () => {
    const { store, sockets } = makeStore()
    store.noteSessionStatus(`idle`)
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    const socket = sockets[0]
    socket.open()
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `tail` }, seq: 40 })
    socket.frame({ t: `activity_synced`, firstSeq: 40, lastSeq: 40, truncated: true })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().canLoadEarlier).toBe(true)
    for (let i = 0; i < 4; i++) {
      await vi.advanceTimersByTimeAsync(15_000)
      socket.frame({ t: `keepalive` })
    }
    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(100)
    expect(sockets).toHaveLength(1)
    socket.sent.length = 0
    expect(store.loadEarlier()).toBe(true)
    expect(JSON.parse(socket.sent[0])).toMatchObject({ t: `history_page`, beforeSeq: 40 })
    socket.frame({
      t: `history_chunk`,
      requestId: `p1`,
      events: [{ kind: `narration`, text: `earlier` }],
      seqs: [39],
      done: true,
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed.map((i) => (i as { text: string }).text)).toEqual([
      `earlier`,
      `tail`,
    ])
    // The publisher comes back: a fresh replay on the same feed.
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `live now` }, seq: 41 })
    socket.frame({ t: `activity_synced`, firstSeq: 41, lastSeq: 41 })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(sockets).toHaveLength(1)
    store.dispose()
  })

  // VAPP-43 NO FEED: no endpoint, no node, every endpoint refused or a join
  // timeout. The relay carries no session content, so there is no fallback:
  // the existing states with their existing copy.
  it(`no feed on a live row = starting, redialing on the backoff`, async () => {
    let reachable = false
    const { store, sockets } = makeStore({ feed: () => reachable })
    store.noteSessionStatus(`running`)
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
    expect(sockets).toHaveLength(0)
    // Still nothing: the phase holds, the backoff keeps going.
    await vi.advanceTimersByTimeAsync(3_100)
    expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
    reachable = true
    await vi.advanceTimersByTimeAsync(6_100)
    expect(sockets).toHaveLength(1)
    sockets[0].open()
    sockets[0].frame({ t: `activity_reset` })
    sockets[0].frame({ t: `activity_synced` })
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    store.dispose()
  })

  // steer-enet.json ROW WAKE: the synced row saying the device has it now
  // cuts the starting backoff short and restarts it at n = 0.
  it(`ROW WAKE: a starting row whose synced row flips to running redials at once`, async () => {
    let reachable = false
    let dials = 0
    const { store, sockets } = makeStore({
      feed: () => {
        dials++
        return reachable
      },
    })
    store.noteSessionStatus(`queued`, { busy: false, deviceId: `mac` })
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
    // Walk the backoff up a few steps.
    await vi.advanceTimersByTimeAsync(3_100)
    await vi.advanceTimersByTimeAsync(6_100)
    const before = dials
    expect(before).toBeGreaterThanOrEqual(3)
    // A row change that is no wake waits the backoff out.
    store.noteSessionStatus(`queued`, { busy: false, deviceId: `mac` })
    await vi.advanceTimersByTimeAsync(10)
    expect(dials).toBe(before)
    // The claim: queued → running redials NOW, no backoff step waited.
    reachable = true
    store.noteSessionStatus(`running`, { busy: false, deviceId: `mac` })
    await vi.advanceTimersByTimeAsync(0)
    expect(dials).toBe(before + 1)
    expect(sockets).toHaveLength(1)
    sockets[0].open()
    sockets[0].frame({ t: `activity_reset` })
    sockets[0].frame({ t: `activity_synced` })
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    store.dispose()
  })

  // steer-enet.json `rowWakeCases`: a starting row waiting out a long
  // backoff step redials at once exactly when the case wakes.
  for (const c of enetFixture.rowWakeCases) {
    it(`rowWakeCases: ${c.name} = ${c.wake ? `redial now` : `wait`}`, async () => {
      let dials = 0
      const { store } = makeStore({
        feed: () => {
          dials++
          return false
        },
      })
      const from = c.from as { status: string; busy: boolean; deviceId: string | null } | null
      const to = c.to as { status: string; busy: boolean; deviceId: string | null }
      if (from) store.noteSessionStatus(from.status as never, { busy: from.busy, deviceId: from.deviceId })
      store.connect()
      await vi.advanceTimersByTimeAsync(0)
      await vi.advanceTimersByTimeAsync(3_100)
      expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
      const before = dials
      store.noteSessionStatus(to.status as never, { busy: to.busy, deviceId: to.deviceId })
      await vi.advanceTimersByTimeAsync(10)
      expect(dials - before).toBe(c.wake ? 1 : 0)
      store.dispose()
    })
  }

  it(`ROW WAKE: the backoff restarts at n = 0 after a wake`, async () => {
    let dials = 0
    const { store } = makeStore({
      feed: () => {
        dials++
        return false
      },
    })
    store.noteSessionStatus(`running`, { busy: false, deviceId: `mac` })
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    await vi.advanceTimersByTimeAsync(3_100)
    await vi.advanceTimersByTimeAsync(6_100)
    await vi.advanceTimersByTimeAsync(12_100)
    const before = dials
    // A turn starts: redial at once, then the FIRST backoff step again.
    store.noteSessionStatus(`running`, { busy: true, deviceId: `mac` })
    await vi.advanceTimersByTimeAsync(0)
    expect(dials).toBe(before + 1)
    await vi.advanceTimersByTimeAsync(3_100)
    expect(dials).toBe(before + 2)
    store.dispose()
  })

  it(`ROW WAKE: a wake while a dial is out redials as soon as it says no feed`, async () => {
    let dials = 0
    let answer: ((ok: null) => void) | null = null
    const store = createSteerSessionStore(`session-1`, {
      openFeed: () => {
        dials++
        return new Promise((resolve) => {
          answer = resolve
        })
      },
    })
    store.noteSessionStatus(`queued`, { busy: false, deviceId: `mac` })
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    expect(dials).toBe(1)
    // The device moves while the first dial is still out.
    store.noteSessionStatus(`queued`, { busy: false, deviceId: `server` })
    await vi.advanceTimersByTimeAsync(0)
    expect(dials).toBe(1)
    answer!(null)
    await vi.advanceTimersByTimeAsync(0)
    expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
    await vi.advanceTimersByTimeAsync(10)
    expect(dials).toBe(2)
    store.dispose()
  })

  it(`#EXP-1703: no feed on a live row whose device is away redials every staleMs, not on the backoff`, async () => {
    let reachable = false
    let dials = 0
    const { store, sockets } = makeStore({
      feed: () => {
        dials++
        return reachable
      },
    })
    store.noteSessionStatus(`idle`)
    store.noteHostOffline(true)
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
    const first = dials
    // The starting backoff would have redialled several times by now.
    await vi.advanceTimersByTimeAsync(STEER_ENET_STALE_MS - 100)
    expect(dials).toBe(first)
    reachable = true
    await vi.advanceTimersByTimeAsync(200)
    expect(sockets).toHaveLength(1)
    store.dispose()
  })

  it(`no feed on an ended row = ended with the device-offline copy`, async () => {
    const openFeed = vi.fn(async () => null)
    const store = createSteerSessionStore(`session-1`, { openFeed })
    store.noteSessionStatus(`ended`)
    store.noteDeviceLabel(`buildbox`)
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    expect(store.getSnapshot().phase).toEqual({
      kind: `ended`,
      detail: `buildbox is offline. The transcript lives on that machine.`,
    })
    expect(openFeed).toHaveBeenCalledTimes(1)
    store.dispose()
  })

  // VAPP-169 OFFLINE REDIAL: the device-offline ended keeps redialing (the
  // stale timer, a wakeup, the device's presence flip online), holding the
  // phase; a feed swaps the offline copy for the transcript.
  describe(`the device-offline copy redials (offlineRedial)`, () => {
    const offline = {
      kind: `ended`,
      detail: `buildbox is offline. The transcript lives on that machine.`,
    }
    const offlineStore = async () => {
      let reachable = false
      const made = makeStore({ feed: () => reachable })
      // Watched (an unwatched ended store frees itself after ENDED_GRACE_MS).
      made.store.subscribe(() => {})
      made.store.noteSessionStatus(`ended`)
      made.store.noteDeviceLabel(`buildbox`)
      made.store.connect()
      await vi.advanceTimersByTimeAsync(0)
      expect(made.store.getSnapshot().phase).toEqual(offline)
      return { ...made, comeBack: () => (reachable = true) }
    }

    for (const c of enetFixture.offlineRedial.filter((c) => c.phase === `offline`)) {
      it(`${c.name}`, async () => {
        const { store, sockets, comeBack } = await offlineStore()
        comeBack()
        if (c.trigger === `staleTimer`) {
          await vi.advanceTimersByTimeAsync(STEER_ENET_STALE_MS - 1_000)
          expect(sockets).toHaveLength(0)
          await vi.advanceTimersByTimeAsync(1_100)
        } else if (c.trigger === `presenceOnline`) {
          store.kick(`device-online`)
          await vi.advanceTimersByTimeAsync(0)
        } else if (c.trigger === `wakeup`) {
          store.kick(`visible`)
          await vi.advanceTimersByTimeAsync(0)
        }
        // presenceOffline is never a kick: nothing dials before the timer.
        expect(sockets.length > 0).toBe(c.redial)
        if (c.redial) {
          // The redial holds the offline copy until the feed answers.
          expect(store.getSnapshot().phase).toEqual(offline)
          sockets[0].open()
          sockets[0].frame({ t: `activity_reset` })
          sockets[0].frame({ t: `activity`, event: { kind: `narration`, text: `back` }, seq: 0 })
          sockets[0].frame({ t: `activity_synced`, firstSeq: 0, lastSeq: 0 })
          sockets[0].frame({ t: `bye`, outcome: `history` })
          sockets[0].serverClose(1000)
          await vi.advanceTimersByTimeAsync(100)
          expect(store.getSnapshot().phase).toEqual({ kind: `ended` })
          expect(
            store.getSnapshot().feed.map((item) => (item as { text: string }).text)
          ).toEqual([`back`])
        }
        store.dispose()
      })
    }

    // VAPP-173: the feed answers before the row flips running.
    it(`a run back whose feed answers before the row flips goes live on the flip`, async () => {
      const { store, sockets, comeBack } = await offlineStore()
      comeBack()
      store.kick(`device-online`)
      await vi.advanceTimersByTimeAsync(0)
      sockets[0].open()
      sockets[0].frame({ t: `activity_reset` })
      sockets[0].frame({ t: `activity_synced` })
      await vi.advanceTimersByTimeAsync(100)
      expect(store.getSnapshot().phase).toEqual({ kind: `ended` })
      sockets[0].frame({ t: `keepalive` })
      store.noteSessionStatus(`running`)
      expect(store.getSnapshot().phase).toEqual({ kind: `live` })
      store.dispose()
    })

    it(`a bye-ended transcript stays ended when the row flips`, async () => {
      const { store, sockets, comeBack } = await offlineStore()
      comeBack()
      store.kick(`device-online`)
      await vi.advanceTimersByTimeAsync(0)
      sockets[0].open()
      sockets[0].frame({ t: `activity_reset` })
      sockets[0].frame({ t: `activity_synced` })
      sockets[0].frame({ t: `bye`, outcome: `history` })
      store.noteSessionStatus(`running`)
      expect(store.getSnapshot().phase).toEqual({ kind: `ended` })
      store.dispose()
    })

    it(`a redial that finds no feed again keeps the copy and the timer`, async () => {
      const { store, sockets, comeBack } = await offlineStore()
      store.kick(`device-online`)
      await vi.advanceTimersByTimeAsync(0)
      expect(store.getSnapshot().phase).toEqual(offline)
      comeBack()
      await vi.advanceTimersByTimeAsync(STEER_ENET_STALE_MS + 100)
      expect(sockets).toHaveLength(1)
      store.dispose()
    })

    for (const c of enetFixture.offlineRedial.filter((c) => c.phase === `ended`)) {
      it(`${c.name}`, async () => {
        const { store, sockets } = makeStore()
        store.noteSessionStatus(`ended`)
        store.connect()
        await vi.advanceTimersByTimeAsync(0)
        sockets[0].open()
        sockets[0].frame({ t: `activity_reset` })
        sockets[0].frame({ t: `activity_synced` })
        sockets[0].frame({ t: `bye`, outcome: `history` })
        sockets[0].serverClose(1000)
        expect(store.getSnapshot().phase).toEqual({ kind: `ended` })
        if (c.trigger === `presenceOnline`) store.kick(`device-online`)
        if (c.trigger === `wakeup`) store.kick(`visible`)
        await vi.advanceTimersByTimeAsync(STEER_ENET_STALE_MS + 100)
        expect(sockets).toHaveLength(c.redial ? 2 : 1)
        store.dispose()
      })
    }
  })

  it(`the device-offline copy without a device name`, async () => {
    const store = createSteerSessionStore(`session-1`, { openFeed: async () => null })
    store.noteSessionStatus(`ended`)
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    expect(store.getSnapshot().phase).toEqual({
      kind: `ended`,
      detail: `The device is offline. The transcript lives on that machine.`,
    })
    store.dispose()
  })

  it(`a no_such_session on a live row redials silently, then goes back to starting`, async () => {
    const { store, sockets } = makeStore()
    store.noteSessionStatus(`running`)
    const socket = await goLive(store, sockets)
    socket.frame({ t: `error`, code: `no_such_session` })
    expect(socket.closed).toBe(true)
    socket.serverClose(1000)
    // EXP-1487: the drop of a live feed is silent.
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    await vi.advanceTimersByTimeAsync(3_100)
    expect(sockets).toHaveLength(2)
    // Past the grace and two failed redials, `starting` keeps its own rule.
    for (let i = 0; i < 2; i++) {
      const last = sockets[sockets.length - 1]
      last.open()
      last.frame({ t: `error`, code: `no_such_session` })
      last.serverClose(1000)
      if (i === 0) {
        expect(store.getSnapshot().phase.kind).toBe(`live`)
        await vi.advanceTimersByTimeAsync(30_100)
      }
    }
    expect(store.getSnapshot().phase.kind).toBe(`starting`)
    store.dispose()
  })

  it(`snapshot identity is stable between mutations`, async () => {
    const { store, sockets } = makeStore()
    await goLive(store, sockets)
    expect(store.getSnapshot()).toBe(store.getSnapshot())
    expect(store.getDraftSnapshot()).toBe(store.getDraftSnapshot())
    store.dispose()
  })
})

describe(`a lost eNet feed (CLOSE_ENET_LOST)`, () => {
  it(`redials silently — phase stays live, feed retained, no Disconnected`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `keep` } })
    await vi.advanceTimersByTimeAsync(1_000)

    socket.serverClose(CLOSE_ENET_LOST)
    // The eviction is not surfaced as a phase change: the phase holds and the
    // feed stays — but `connected` dips so send affordances dim honestly.
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().feed).toHaveLength(1)
    expect(store.getSnapshot().connected).toBe(false)

    // A redial is scheduled (jittered 1.5-3s first step).
    await vi.advanceTimersByTimeAsync(3_100)
    expect(sockets).toHaveLength(2)
    sockets[1].open()
    sockets[1].frame({ t: `activity_reset` })
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().connected).toBe(true)
    store.dispose()
  })

  // EXP-781: a stored replay of an ENDED row cut short is retried from
  // scratch (the staged half is dropped on close); a device gone by then
  // lands on the no-feed path.
  it(`an ended row redials once, then shows the device offline`, async () => {
    let reachable = true
    const { store, sockets } = makeStore({ feed: () => reachable })
    store.noteSessionStatus(`ended`)
    store.noteDeviceLabel(`buildbox`)
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    const socket = sockets[0]
    socket.open()
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `half` } })
    socket.serverClose(CLOSE_ENET_LOST)
    expect(store.getSnapshot().phase.kind).not.toBe(`closed`)
    await vi.advanceTimersByTimeAsync(3_100)
    expect(sockets).toHaveLength(2)
    sockets[1].open()
    sockets[1].frame({ t: `activity_reset` })
    sockets[1].frame({ t: `activity`, event: { kind: `narration`, text: `whole` } })
    sockets[1].frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(
      store.getSnapshot().feed.map((item) => (item as { text: string }).text)
    ).toEqual([`whole`])
    reachable = false
    sockets[1].serverClose(CLOSE_ENET_LOST)
    await vi.advanceTimersByTimeAsync(3_100)
    expect(store.getSnapshot().phase).toEqual({
      kind: `ended`,
      detail: `buildbox is offline. The transcript lives on that machine.`,
    })
    expect(store.getSnapshot().feed).toHaveLength(1)
    store.dispose()
  })

  it(`a drop shown as lost stays closed (manual Reconnect)`, async () => {
    const { store, sockets } = makeStore()
    await goLive(store, sockets)
    await dropUntilLost(store, sockets)
    expect(store.getSnapshot().phase.kind).toBe(`closed`)
    const dialed = sockets.length
    await vi.advanceTimersByTimeAsync(60_000)
    expect(sockets).toHaveLength(dialed)
    store.reconnect()
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(dialed + 1)
    store.dispose()
  })
})

// EXP-1487 (steer-enet.json LOST BANNER): a live feed that drops redials
// silently; "Connection lost" only after graceMs down AND failedRedials.
describe(`the lost banner (EXP-1487)`, () => {
  it(`replays lostBannerCases`, () => {
    for (const c of enetFixture.lostBannerCases) {
      expect(steerShowConnectionLost(c.downMs, c.failedRedials), c.name).toBe(c.show)
    }
  })

  it(`a transient drop never shows closed; a successful join resets the count`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `keep` } })
    await vi.advanceTimersByTimeAsync(100)
    socket.serverClose(1006)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().feed).toHaveLength(1)
    // One failed redial, well past the grace: still silent.
    await vi.advanceTimersByTimeAsync(3_100)
    expect(sockets).toHaveLength(2)
    await vi.advanceTimersByTimeAsync(STEER_ENET_LOST_GRACE_MS)
    sockets[1].serverClose(1006)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    // The next redial joins: the drop is over.
    await vi.advanceTimersByTimeAsync(30_100)
    expect(sockets).toHaveLength(3)
    sockets[2].open()
    sockets[2].frame({ t: `activity_reset` })
    sockets[2].frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().connected).toBe(true)
    // A fresh drop counts from zero: one failure is silent again.
    sockets[2].serverClose(1006)
    await vi.advanceTimersByTimeAsync(30_100)
    expect(sockets).toHaveLength(4)
    sockets[3].serverClose(1006)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    store.dispose()
  })

  it(`two quick failures inside the grace stay silent; past it the drop shows`, async () => {
    vi.spyOn(Math, `random`).mockReturnValue(0)
    const { store, sockets } = makeStore()
    await goLive(store, sockets)
    sockets[0].serverClose(1006)
    // Backoff 1.5s, then 3s: two failures 4.5s after the drop.
    await vi.advanceTimersByTimeAsync(1_500)
    sockets[1].serverClose(1006)
    await vi.advanceTimersByTimeAsync(3_000)
    sockets[2].serverClose(1006)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    await vi.advanceTimersByTimeAsync(6_000)
    expect(sockets).toHaveLength(4)
    sockets[3].serverClose(1006)
    expect(store.getSnapshot().phase).toEqual({ kind: `closed`, terminal: false })
    vi.mocked(Math.random).mockRestore()
    store.dispose()
  })

  it(`no feed on the redials of a live row shows lost after the rule, never starting`, async () => {
    let reachable = true
    const { store, sockets } = makeStore({ feed: () => reachable })
    store.noteSessionStatus(`running`)
    await goLive(store, sockets)
    reachable = false
    sockets[0].serverClose(CLOSE_ENET_LOST)
    await vi.advanceTimersByTimeAsync(3_100)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    await vi.advanceTimersByTimeAsync(30_100)
    expect(store.getSnapshot().phase).toEqual({ kind: `closed`, terminal: false })
    store.dispose()
  })

  it(`an unauthorized refusal is never held`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `error`, code: `unauthorized` })
    socket.serverClose(1000)
    expect(store.getSnapshot().phase).toMatchObject({ kind: `closed`, terminal: true })
    store.dispose()
  })
})

// EXP-625: revival is driven by whether a dial is ALIVE, not by the phase
// alone. A mute socket used to strand the viewer on
// "Connecting…" with nothing to click.
describe(`stuck dials`, () => {
  it(`closes a socket that opens but never answers the join`, async () => {
    const { store, sockets } = makeStore()
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    const socket = sockets[0]
    socket.open()
    expect(store.getSnapshot().phase.kind).toBe(`connecting`)
    await vi.advanceTimersByTimeAsync(15_100)
    expect(socket.closed).toBe(true)
    // The store closes it; the browser then fires onclose as usual.
    socket.serverClose(1006)
    expect(store.getSnapshot().phase.kind).toBe(`closed`)
    store.dispose()
  })
})

describe(`kick (wakeup nudge)`, () => {
  it(`redials a closed store whose session is still running`, async () => {
    const { store, sockets } = makeStore()
    await goLive(store, sockets)
    await dropUntilLost(store, sockets)
    expect(store.getSnapshot().phase.kind).toBe(`closed`)
    const dialed = sockets.length
    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(dialed + 1)
    store.dispose()
  })

  it(`leaves a closed store alone once the session ended`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    store.noteSessionStatus(`ended`)
    socket.serverClose(1006)
    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(1_000)
    expect(sockets).toHaveLength(1)
    store.dispose()
  })

  it(`is a no-op on a live store`, async () => {
    const { store, sockets } = makeStore()
    await goLive(store, sockets)
    store.kick(`visible`)
    store.kick(`online`)
    await vi.advanceTimersByTimeAsync(1_000)
    expect(sockets).toHaveLength(1)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    store.dispose()
  })

  it(`retries a starting store immediately instead of waiting out the backoff`, async () => {
    const { store, sockets } = makeStore()
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    sockets[0].open()
    sockets[0].frame({ t: `error`, code: `no_such_session` })
    sockets[0].serverClose(4001)
    expect(store.getSnapshot().phase.kind).toBe(`starting`)

    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(2)
    // The pending backoff redial was cancelled, not merely beaten.
    expect(store.getSnapshot().phase.kind).toBe(`starting`)
    await vi.advanceTimersByTimeAsync(5_000)
    expect(sockets).toHaveLength(2)
    store.dispose()
  })

  it(`closes the in-flight dial's socket instead of leaking a duplicate viewer`, async () => {
    const { store, sockets } = makeStore()
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    sockets[0].open()
    sockets[0].frame({ t: `error`, code: `no_such_session` })
    sockets[0].serverClose(4001)
    expect(store.getSnapshot().phase.kind).toBe(`starting`)

    // The backoff redial lands and its socket opens + joins, but the relay
    // has not answered the join yet — the dial is still in flight.
    await vi.advanceTimersByTimeAsync(5_000)
    expect(sockets).toHaveLength(2)
    sockets[1].open()
    expect(store.getSnapshot().connected).toBe(true)

    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(3)
    // The abandoned socket is CLOSED, not merely ignored: an open one stays
    // joined at the relay as a second viewer.
    expect(sockets[1].closed).toBe(true)
    expect(sockets[2].closed).toBe(false)

    // The successor is the only live socket — it joins and goes live.
    sockets[2].open()
    sockets[2].frame({ t: `activity_reset` })
    await vi.advanceTimersByTimeAsync(0)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().connected).toBe(true)
    store.dispose()
  })
})

describe(`registry wakeups`, () => {
  it(`the visibilitychange listener kicks every retained store`, () => {
    const store = acquireSteerSession(`wake-1`)
    const kick = vi.spyOn(store, `kick`)
    Object.defineProperty(document, `visibilityState`, {
      configurable: true,
      get: () => `visible`,
    })
    document.dispatchEvent(new Event(`visibilitychange`))
    expect(kick).toHaveBeenCalledWith(`visible`)

    // The pair is removed once the registry empties.
    disposeAllSteerSessions()
    kick.mockClear()
    document.dispatchEvent(new Event(`visibilitychange`))
    expect(kick).not.toHaveBeenCalled()
  })
})

describe(`draft`, () => {
  const image = (name: string) =>
    new File([`x`], name, { type: `image/png` })

  it(`text and images survive a disconnect and redial`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    store.setDraftText(`half-typed thought`)
    store.addDraftImages([image(`a.png`)])
    socket.serverClose(CLOSE_ENET_LOST)
    await vi.advanceTimersByTimeAsync(3_100)
    expect(store.getDraftSnapshot().text).toBe(`half-typed thought`)
    expect(store.getDraftSnapshot().images).toHaveLength(1)
    store.dispose()
  })

  it(`two successive adds both land (the stale-closure regression)`, () => {
    const { store } = makeStore()
    store.addDraftImages([image(`a.png`)])
    store.addDraftImages([image(`b.png`)])
    expect(store.getDraftSnapshot().images).toHaveLength(2)
    store.dispose()
  })

  it(`stages any file beside images, rejects oversize and over-cap extras with counts`, () => {
    const { store } = makeStore()
    const notImage = new File([`x`], `a.txt`, { type: `text/plain` })
    expect(store.addDraftImages([notImage])).toEqual({
      rejected: 0,
      overflow: 0,
      fileOverflow: 0,
      added: 1,
      addedImages: 0,
    })
    expect(store.getDraftSnapshot().images[0]!.kind).toBe(`file`)
    const huge = new File([`x`], `huge.zip`, { type: `application/zip` })
    Object.defineProperty(huge, `size`, { value: 51 * 1024 * 1024 })
    expect(store.addDraftImages([huge]).rejected).toBe(1)
    // #EXP-2900: one cap for images and files together; the file is in.
    const many = Array.from({ length: MAX_STEER_ATTACHMENTS }, (_, n) => image(`${n}.png`))
    const result = store.addDraftImages(many)
    expect(result.rejected).toBe(0)
    expect(result.overflow).toBeGreaterThan(0)
    // `addedImages` is what the composer numbers its `[Image #N]` markers
    // from (EXP-698) — the over-cap extras never joined the strip.
    expect(result.addedImages).toBe(MAX_STEER_ATTACHMENTS - 1)
    expect(result.added).toBe(MAX_STEER_ATTACHMENTS - 1)
    store.dispose()
  })

  it(`stamps the server filename on an uploaded file`, () => {
    const { store } = makeStore()
    store.addDraftImages([new File([`x`], `a b.pdf`, { type: `application/pdf` })])
    const url = store.getDraftSnapshot().images[0]!.url
    store.setDraftImageUploaded(url, `f1`, `a b.pdf`)
    expect(store.getDraftSnapshot().images[0]).toMatchObject({
      uploadedId: `f1`,
      uploadedName: `a b.pdf`,
    })
    store.dispose()
  })

  it(`clearDraftAfterSend revokes every blob URL and empties the draft`, () => {
    const { store } = makeStore()
    store.setDraftText(`hello`)
    store.addDraftImages([image(`a.png`), image(`b.png`)])
    store.clearDraftAfterSend()
    expect(store.getDraftSnapshot()).toEqual({ text: ``, images: [] })
    expect(URL.revokeObjectURL).toHaveBeenCalledTimes(2)
  })

  it(`dispose revokes pending blob URLs`, () => {
    const { store } = makeStore()
    store.addDraftImages([image(`a.png`)])
    store.dispose()
    expect(URL.revokeObjectURL).toHaveBeenCalledTimes(1)
  })
})

describe(`sending`, () => {
  it(`sendMessage chunks text, appends a local echo, and reports success`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    const before = socket.sent.length
    expect(store.sendMessage(`do the thing`)).toBe(true)
    expect(socket.sent.length).toBe(before + 2) // text + \r
    expect(store.getSnapshot().feed.at(-1)).toMatchObject({
      kind: `user_message`,
      text: `do the thing`,
    })
    store.dispose()
  })

  it(`#EXP-3020: a message spoken on an ARC is its words, never the agent's skill`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `user_message`, text: `What is next?\n\n[arc] The user spoke this on their ARC. Answer it as this skill says:\n\n# Skill` },
      seq: 12,
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed.at(-1)).toMatchObject({ kind: `user_message`, text: `What is next?` })
    store.dispose()
  })

  // EXP-783: the echo is a row this client made up, so it inherits the newest
  // sequence it has seen — the feed stays monotonic and a later replay can
  // still measure the prefix against its span.
  it(`a local echo inherits the newest sequence on screen`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `narration`, text: `working` },
      seq: 12,
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.sendMessage(`and now this`)).toBe(true)
    expect(store.getSnapshot().feed.at(-1)).toMatchObject({
      kind: `user_message`,
      seq: 12,
    })
    const feed = store.getSnapshot().feed
    expect(feed.every((item, ix) => ix === 0 || feed[ix - 1].seq <= item.seq)).toBe(
      true
    )
    store.dispose()
  })

  it(`sendMessage returns false with no open socket (draft is kept by the caller)`, () => {
    const { store } = makeStore()
    expect(store.sendMessage(`too early`)).toBe(false)
  })

  // EXP-861: sent mid-turn, the DEVICE queues the message — the strip shows
  // it and the real `user_message` row arrives when it is delivered, so no
  // echo (an echo's dedupe would swallow that row). The frames still go out.
  it(`appends no echo while the turn is started`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `turn`, state: `started` } })
    await vi.advanceTimersByTimeAsync(100)
    const before = socket.sent.length
    expect(store.sendMessage(`later please`)).toBe(true)
    expect(socket.sent.length).toBe(before + 2)
    expect(store.getSnapshot().feed).toEqual([])
    // The delivered row is NOT deduped away as an echo.
    socket.frame({ t: `activity`, event: { kind: `turn`, state: `ended` } })
    socket.frame({
      t: `activity`,
      event: { kind: `user_message`, text: `later please` },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toEqual([
      expect.objectContaining({ kind: `user_message`, text: `later please` }),
    ])
    store.dispose()
  })

  it(`appends no echo while compacting`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `compaction`, phase: `started` },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.sendMessage(`after the fold`)).toBe(true)
    expect(store.getSnapshot().feed).toEqual([])
    store.dispose()
  })

  it(`still echoes when idle and not compacting`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `turn`, state: `started` } })
    socket.frame({ t: `activity`, event: { kind: `turn`, state: `ended` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.sendMessage(`now`)).toBe(true)
    expect(store.getSnapshot().feed.at(-1)).toMatchObject({
      kind: `user_message`,
      text: `now`,
    })
    store.dispose()
  })

  it(`unqueue sends the exact frame and drops the entry from the slot`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `queue`,
        messages: [
          { id: `m1`, text: `one` },
          { id: `m2`, text: `two` },
        ],
      },
    })
    await vi.advanceTimersByTimeAsync(100)
    socket.sent.length = 0
    expect(store.unqueue(`m1`)).toBe(true)
    expect(socket.sent).toEqual([`{"t":"unqueue","id":"m1"}`])
    expect(store.getSnapshot().queue).toEqual([{ id: `m2`, text: `two` }])
    store.dispose()
  })

  it(`unqueue returns false with no open socket`, () => {
    const { store } = makeStore()
    expect(store.unqueue(`m1`)).toBe(false)
  })

  // EXP-873: a Stop drops every message the agent has not read yet (held and
  // sent alike — the CLI's own `cancel_queued`), so the text goes back into
  // the composer, in order, rather than vanishing; the device's empty `queue`
  // frame then confirms what the store already did.
  it(`interrupt hands the unread messages back to the draft`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `queue`,
        messages: [
          { id: `m1`, text: `one`, sent: true },
          { id: `m2`, text: `two` },
        ],
      },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().queue).toHaveLength(2)
    expect(store.interrupt()).toBe(true)
    expect(socket.sent.at(-1)).toBe(`{"t":"interrupt"}`)
    expect(store.getSnapshot().queue).toEqual([])
    expect(store.getDraftSnapshot().text).toBe(`one\ntwo`)
    // Nothing queued: a Stop touches no draft.
    store.setDraftText(`keep me`)
    expect(store.interrupt()).toBe(true)
    expect(store.getDraftSnapshot().text).toBe(`keep me`)
    store.dispose()
  })

  // EXP-1342: the web's Stop goes through `sessions.stop`, not the socket —
  // the queue still comes back to the draft (and out through takeDraftText
  // into the composer's own field), and a straggling `user_message` for a
  // dropped line never paints a row beside the text about to be resent.
  it(`noteStopped hands the queue back and never paints a dropped message`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `queue`, messages: [{ id: `m1`, text: `one`, sent: true }, { id: `m2`, text: `two` }] },
    })
    await vi.advanceTimersByTimeAsync(100)
    socket.sent.length = 0
    expect(store.noteStopped()).toBe(true)
    expect(socket.sent).toEqual([])
    expect(store.getSnapshot().queue).toEqual([])
    expect(store.takeDraftText()).toBe(`one\ntwo`)
    expect(store.takeDraftText()).toBe(``)
    socket.frame({ t: `activity`, event: { kind: `user_message`, text: `one` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed.filter((row) => row.kind === `user_message`)).toEqual([])
    // Once: the same text sent again later renders as its own row.
    socket.frame({ t: `activity`, event: { kind: `user_message`, text: `one` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed.filter((row) => row.kind === `user_message`)).toHaveLength(1)
    // Nothing queued: nothing comes back.
    expect(store.noteStopped()).toBe(false)
    store.dispose()
  })

  it(`mergeHeldIntoDraft keeps a draft in progress first`, () => {
    expect(mergeHeldIntoDraft(``, [`a`, `b`])).toBe(`a\nb`)
    expect(mergeHeldIntoDraft(`draft`, [`a`])).toBe(`draft\n\na`)
    expect(mergeHeldIntoDraft(`draft`, [])).toBe(`draft`)
  })

  it(`interrupt returns false with no open socket and keeps the queue`, () => {
    const { store } = makeStore()
    expect(store.interrupt()).toBe(false)
  })

  // The engine gates on ITS turn state, the echo on this viewer's: sent while
  // another viewer's turn was running, the message is echoed here AND held by
  // the device. The `queue` frame naming it takes the echo row back — the
  // strip is its only home — so a delivery long after ECHO_TTL_MS renders
  // the real row exactly once instead of beside a stale echo.
  it(`a queue frame takes back the echo of a message the engine held`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    expect(store.sendMessage(`held one`)).toBe(true)
    expect(store.getSnapshot().feed).toEqual([
      expect.objectContaining({ kind: `user_message`, text: `held one` }),
    ])
    socket.frame({
      t: `activity`,
      event: { kind: `queue`, messages: [{ id: `m1`, text: `held one` }] },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toEqual([])
    expect(store.getSnapshot().queue).toEqual([{ id: `m1`, text: `held one` }])

    // Delivered well past the echo TTL: no echo left to dedupe against, and
    // no stale row to double it.
    await vi.advanceTimersByTimeAsync(6 * 60_000)
    socket.frame({ t: `activity`, event: { kind: `queue`, messages: [] } })
    socket.frame({
      t: `activity`,
      event: { kind: `user_message`, text: `held one` },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().queue).toEqual([])
    expect(
      store.getSnapshot().feed.filter((item) => item.kind === `user_message`)
    ).toEqual([expect.objectContaining({ text: `held one` })])
    store.dispose()
  })

  it(`a queue frame leaves echoes it does not name alone`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    expect(store.sendMessage(`keep me`)).toBe(true)
    socket.frame({
      t: `activity`,
      event: { kind: `queue`, messages: [{ id: `m1`, text: `someone else` }] },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toEqual([
      expect.objectContaining({ kind: `user_message`, text: `keep me` }),
    ])
    // Its own delivery still dedupes against the surviving echo.
    socket.frame({ t: `activity`, event: { kind: `user_message`, text: `keep me` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toHaveLength(1)
    store.dispose()
  })

  // The queue dies with the run — the held text goes back to the composer
  // (the strip's X path) instead of vanishing with an unattended end.
  it(`an ended run hands the queued text back to an empty draft, in order`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `queue`,
        messages: [
          { id: `m1`, text: `first` },
          { id: `m2`, text: `second` },
        ],
      },
    })
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({ t: `bye`, outcome: `ended` })
    socket.serverClose(4001)
    expect(store.getSnapshot().phase.kind).toBe(`ended`)
    expect(store.getSnapshot().queue).toEqual([])
    expect(store.getDraftSnapshot().text).toBe(`first\nsecond`)
    store.dispose()
  })

  it(`an ended run appends the queued text after a non-empty draft`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    store.setDraftText(`typing this`)
    socket.frame({
      t: `activity`,
      event: { kind: `queue`, messages: [{ id: `m1`, text: `held` }] },
    })
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({ t: `bye`, outcome: `ended` })
    socket.serverClose(4001)
    expect(store.getDraftSnapshot().text).toBe(`typing this\n\nheld`)
    store.dispose()
  })

  it(`an ended run with nothing queued leaves the draft alone`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    store.setDraftText(`typing this`)
    socket.frame({ t: `bye`, outcome: `ended` })
    socket.serverClose(4001)
    expect(store.getDraftSnapshot().text).toBe(`typing this`)
    store.dispose()
  })
})

// EXP-672: answers go out ONLY as the semantic `answer` frame, naming the
// card's wire id — the legacy raw-keystroke path (and its multi-select
// toggle) is gone.
describe(`answering questions`, () => {
  const card = (questionId: string) =>
    ({
      id: 1,
      seq: 1,
      kind: `question` as const,
      text: `Which approach?`,
      options: [{ label: `Refactor`, key: `1` }],
      multiSelect: false,
      planMode: false,
      questionId,
    })

  it(`sends one answer frame and locks the card`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.sent.length = 0
    store.answerQuestion(card(`tu_1`), [`1`], [`Refactor`])
    expect(socket.sent.map((s) => JSON.parse(s))).toEqual([
      { t: `answer`, questionId: `tu_1`, keys: [`1`] },
    ])
    expect(store.getSnapshot().answerStates[`tu_1`]).toMatchObject({
      status: `sending`,
      labels: [`Refactor`],
    })
    store.dispose()
  })

  it(`a locked card never fires twice`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    store.answerQuestion(card(`tu_1`), [`1`], [`Refactor`])
    socket.sent.length = 0
    store.answerQuestion(card(`tu_1`), [`1`], [`Refactor`])
    expect(socket.sent).toEqual([])
    store.dispose()
  })
})

describe(`registry lifecycle`, () => {
  it(`an unsubscribed ended store self-disposes after the grace delay`, async () => {
    const { store, sockets, disposed } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `bye`, outcome: `ended` })
    socket.serverClose(4001)
    expect(disposed.current).toBe(false)
    await vi.advanceTimersByTimeAsync(6_000)
    expect(disposed.current).toBe(true)
  })

  it(`a subscriber cancels the ended self-dispose until it unsubscribes`, async () => {
    const { store, sockets, disposed } = makeStore()
    const unsubscribe = store.subscribe(() => {})
    const socket = await goLive(store, sockets)
    socket.frame({ t: `bye`, outcome: `ended` })
    socket.serverClose(4001)
    await vi.advanceTimersByTimeAsync(60_000)
    expect(disposed.current).toBe(false)
    unsubscribe()
    await vi.advanceTimersByTimeAsync(6_000)
    expect(disposed.current).toBe(true)
  })

  it(`reap waits out the grace period and spares kept/subscribed stores`, async () => {
    const { store, disposed } = makeStore()
    store._scheduleReap()
    await vi.advanceTimersByTimeAsync(30_000)
    expect(disposed.current).toBe(false)
    // A keep within the window cancels the reap entirely.
    store._cancelReap()
    await vi.advanceTimersByTimeAsync(120_000)
    expect(disposed.current).toBe(false)
    // Un-kept again and left alone → disposed after the full grace.
    store._scheduleReap()
    await vi.advanceTimersByTimeAsync(61_000)
    expect(disposed.current).toBe(true)
  })
})

// EXP-648: the relay ticks a `keepalive` to every joined viewer every 15s, so
// a live socket that has been mute for three of them is dead (an OS-killed
// connection under a suspended tab that never delivered a close frame) —
// NOT an agent parked on a question or plan approval. Mirrors the mobile
// viewers' 45s window.
describe(`live staleness (EXP-648)`, () => {
  it(`keepalive frames keep a live socket fresh — a kick stays a no-op`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    await vi.advanceTimersByTimeAsync(40_000)
    socket.frame({ t: `keepalive` })
    await vi.advanceTimersByTimeAsync(40_000)
    // 80s since the join answer, 40s since the beat: fresh.
    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(1)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().connected).toBe(true)
    expect(store.getSnapshot().feed).toHaveLength(0)
    store.dispose()
  })

  it(`redials silently once a live socket has been mute past the stale window`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `working` } })
    await vi.advanceTimersByTimeAsync(1_000)
    expect(store.getSnapshot().feed).toHaveLength(1)

    await vi.advanceTimersByTimeAsync(45_100)
    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(2)
    // The dead socket is CLOSED (never a duplicate viewer at the relay), the
    // phase holds so nothing flashes "Disconnected", the feed is retained.
    expect(sockets[0].closed).toBe(true)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().feed).toHaveLength(1)

    // The dead socket's late close is inert (generation gate).
    sockets[0].serverClose(1006)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(sockets).toHaveLength(2)

    sockets[1].open()
    sockets[1].frame({ t: `activity_reset` })
    await vi.advanceTimersByTimeAsync(0)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().connected).toBe(true)
    store.dispose()
  })

  // EXP-639: an ended run has no publisher left, so the silent redial can
  // only draw `no_such_session` and park the viewer in `starting` until the
  // row syncs. Same rule the `closed` case already applies.
  it(`never redials a run the synced row already calls ended`, async () => {
    const { store, sockets } = makeStore()
    await goLive(store, sockets)
    store.noteSessionStatus(`ended`)
    await vi.advanceTimersByTimeAsync(45_100)
    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(1)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    store.dispose()
  })

  it(`a second kick during the silent redial does not double-dial`, async () => {
    const { store, sockets } = makeStore()
    await goLive(store, sockets)
    await vi.advanceTimersByTimeAsync(45_100)
    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(2)

    // visible + online fire back to back: the young redial is left alone.
    store.kick(`online`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(2)
    // Opened + joined but not answered yet: still a young dial.
    sockets[1].open()
    store.kick(`device-online`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(2)

    // A redial the relay never answers is itself retried after the window.
    await vi.advanceTimersByTimeAsync(45_100)
    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(3)
    expect(sockets[1].closed).toBe(true)
    store.dispose()
  })
})

// EXP-648: a "no" a retry cannot turn into a "yes" must not cost one dial per
// visibilitychange/online event per retained store.
describe(`terminal closes (EXP-648)`, () => {
  it(`an unauthorized refusal is terminal; Reconnect still tries`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `error`, code: `unauthorized` })
    expect(socket.closed).toBe(true)
    socket.serverClose(1000)
    expect(store.getSnapshot().phase).toEqual({
      kind: `closed`,
      detail: `unauthorized`,
      terminal: true,
    })
    store.kick(`visible`)
    store.kick(`online`)
    await vi.advanceTimersByTimeAsync(1_000)
    expect(sockets).toHaveLength(1)
    store.reconnect()
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(2)
    store.dispose()
  })

  it(`other closes stay retryable`, async () => {
    const { store, sockets } = makeStore()
    await goLive(store, sockets)
    await dropUntilLost(store, sockets)
    expect(store.getSnapshot().phase).toMatchObject({ kind: `closed`, terminal: false })
    const dialed = sockets.length
    store.kick(`visible`)
    await vi.advanceTimersByTimeAsync(0)
    expect(sockets).toHaveLength(dialed + 1)
    store.dispose()
  })
})

// EXP-724: the compaction strip. `started` opens it, `ended` closes it AND
// writes the persistent marker, and nothing may leave it running forever —
// the agent visibly resuming, a feed reset, the session ending or the
// backstop all take it down.
describe(`compaction`, () => {
  const compaction = (
    phase: `started` | `ended`,
    over: Record<string, unknown> = {}
  ) => ({ t: `activity`, event: { kind: `compaction`, phase, ...over } })

  it(`started opens the strip and ended closes it with a marker row`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(compaction(`started`, { trigger: `manual` }))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().compacting).toMatchObject({ trigger: `manual` })
    expect(store.getSnapshot().feed).toEqual([])
    socket.frame(compaction(`ended`))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().compacting).toBeNull()
    // The marker carries the sequence of the `ended` event behind it.
    expect(store.getSnapshot().feed).toEqual([
      { id: 0, kind: `compaction`, seq: 1 },
    ])
    store.dispose()
  })

  it(`a bare ended still writes the marker (codex auto-compaction)`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(compaction(`ended`))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().compacting).toBeNull()
    expect(store.getSnapshot().feed).toEqual([
      { id: 0, kind: `compaction`, seq: 0 },
    ])
    store.dispose()
  })

  it(`the agent resuming clears a strip whose ended marker never came`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(compaction(`started`))
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({
      t: `activity`,
      event: { kind: `narration`, text: `Back at it` },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().compacting).toBeNull()
    // No marker row — the fold never reported an end.
    expect(store.getSnapshot().feed).toEqual([
      { id: 0, kind: `narration`, text: `Back at it`, seq: 1 },
    ])
    store.dispose()
  })

  it(`a human turn or a diff leaves the strip standing`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(compaction(`started`))
    socket.frame({ t: `activity`, event: { kind: `user_message`, text: `hi` } })
    socket.frame({ t: `activity`, event: { kind: `diff`, diff: `--- a` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().compacting).not.toBeNull()
    store.dispose()
  })

  it(`the backstop expires the strip after COMPACTION_TIMEOUT_MS`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(compaction(`started`))
    await vi.advanceTimersByTimeAsync(100)
    await vi.advanceTimersByTimeAsync(COMPACTION_TIMEOUT_MS - 1_000)
    expect(store.getSnapshot().compacting).not.toBeNull()
    await vi.advanceTimersByTimeAsync(2_000)
    expect(store.getSnapshot().compacting).toBeNull()
    // An expiry is not a completion: no marker row.
    expect(store.getSnapshot().feed).toEqual([])
    store.dispose()
  })

  it(`a replayed started from long ago expires at once`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(
      compaction(`started`, { at: Date.now() - COMPACTION_TIMEOUT_MS * 2 })
    )
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().compacting).toBeNull()
    store.dispose()
  })

  it(`a committed replay that carries no started drops the strip`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(compaction(`started`))
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({ t: `activity_reset` })
    // Staged, not applied (EXP-751): the strip holds until the replay lands.
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().compacting).not.toBeNull()
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().compacting).toBeNull()
    store.dispose()
  })

  it(`a session that ends mid-fold drops the strip`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(compaction(`started`))
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({ t: `bye`, outcome: `ended` })
    socket.serverClose(1000)
    expect(store.getSnapshot().phase.kind).toBe(`ended`)
    expect(store.getSnapshot().compacting).toBeNull()
    store.dispose()
  })
})

// EXP-785/786: `tool_update` folds INTO its tool row by call id — settle
// state and the per-call diff — and is never a row of its own.
describe(`tool_update folds into the tool row (EXP-785/786)`, () => {
  const toolEvent = (id: string, over: Record<string, unknown> = {}) => ({
    t: `activity`,
    event: {
      kind: `tool`,
      name: `Edit`,
      detail: `src/a.ts`,
      id,
      toolKind: `edit`,
      ...over,
    },
  })
  const updateEvent = (id: string, over: Record<string, unknown> = {}) => ({
    t: `activity`,
    event: { kind: `tool_update`, id, ...over },
  })

  it(`a tool row carries its callId and toolKind`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(toolEvent(`tc-1`))
    socket.frame(toolEvent(`tc-2`, { toolKind: `teleport`, id: `  ` }))
    await vi.advanceTimersByTimeAsync(100)
    const feed = store.getSnapshot().feed
    expect(feed[0]).toMatchObject({
      kind: `tool`,
      name: `Edit`,
      callId: `tc-1`,
      toolKind: `edit`,
    })
    // An unknown kind and a blank id are dropped, not kept as junk.
    expect(feed[1]).toMatchObject({ kind: `tool`, name: `Edit` })
    expect((feed[1] as { callId?: string }).callId).toBeUndefined()
    expect((feed[1] as { toolKind?: string }).toolKind).toBeUndefined()
    store.dispose()
  })

  it(`a settle and a diff fold into the row; a failed settle wins`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(toolEvent(`tc-1`))
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `between` } })
    socket.frame(toolEvent(`tc-2`, { toolKind: `execute`, name: `Bash` }))
    socket.frame(
      updateEvent(`tc-1`, {
        status: `completed`,
        diff: `--- a/src/a.ts\n+++ b/src/a.ts\n@@ -1 +1 @@\n-a\n+b\n`,
      })
    )
    await vi.advanceTimersByTimeAsync(100)
    let feed = store.getSnapshot().feed
    expect(feed).toHaveLength(3)
    expect(feed[0]).toMatchObject({
      kind: `tool`,
      callId: `tc-1`,
      settled: true,
      failed: false,
      diff: `--- a/src/a.ts\n+++ b/src/a.ts\n@@ -1 +1 @@\n-a\n+b\n`,
    })
    expect((feed[2] as { settled?: boolean }).settled).toBeUndefined()

    socket.frame(updateEvent(`tc-1`, { status: `failed` }))
    // A status-less update carrying only a diff never settles.
    socket.frame(updateEvent(`tc-2`, { diff: `+x\n` }))
    await vi.advanceTimersByTimeAsync(100)
    feed = store.getSnapshot().feed
    expect(feed[0]).toMatchObject({ settled: true, failed: true })
    expect((feed[0] as { diff?: string }).diff).toContain(`+b`)
    expect(feed[2]).toMatchObject({ diff: `+x\n` })
    expect((feed[2] as { settled?: boolean }).settled).toBeUndefined()
    store.dispose()
  })

  // EXP-895: an `execute` settle's command output folds onto the tool row and
  // an update carrying none never clears it.
  it(`folds the settle's command output onto the tool row`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(toolEvent(`tc-1`, { toolKind: `execute`, name: `Bash` }))
    await vi.advanceTimersByTimeAsync(100)
    expect(
      (store.getSnapshot().feed[0] as { output?: string }).output
    ).toBeUndefined()
    const printed = `\\ 2 more lines truncated\n42 tests passed\n`
    socket.frame(updateEvent(`tc-1`, { status: `completed`, output: printed }))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toHaveLength(1)
    expect(store.getSnapshot().feed[0]).toMatchObject({
      kind: `tool`,
      callId: `tc-1`,
      settled: true,
      output: printed,
    })
    // A later update with no output — and a BLANK one — leave it alone.
    socket.frame(updateEvent(`tc-1`, { status: `failed` }))
    socket.frame(updateEvent(`tc-1`, { output: `   ` }))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed[0]).toMatchObject({
      failed: true,
      output: printed,
    })
    store.dispose()
  })

  it(`an update for an unknown or evicted id is dropped`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(toolEvent(`tc-1`))
    socket.frame({ t: `activity`, event: { kind: `tool`, name: `Grep` } })
    socket.frame(updateEvent(`tc-nope`, { status: `failed`, diff: `+never\n` }))
    socket.frame(updateEvent(``, { status: `completed` }))
    await vi.advanceTimersByTimeAsync(100)
    const feed = store.getSnapshot().feed
    expect(feed).toHaveLength(2)
    expect((feed[0] as { settled?: boolean }).settled).toBeUndefined()
    expect((feed[1] as { settled?: boolean }).settled).toBeUndefined()
    store.dispose()
  })

  it(`folds into the NEWEST row with that id`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(toolEvent(`tc-1`))
    socket.frame(toolEvent(`tc-1`))
    socket.frame(updateEvent(`tc-1`, { status: `completed` }))
    await vi.advanceTimersByTimeAsync(100)
    const feed = store.getSnapshot().feed
    expect((feed[0] as { settled?: boolean }).settled).toBeUndefined()
    expect(feed[1]).toMatchObject({ settled: true, failed: false })
    store.dispose()
  })

  it(`a replayed update still folds after the staged commit`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity_reset` })
    socket.frame(toolEvent(`tc-1`))
    socket.frame(updateEvent(`tc-1`, { status: `failed` }))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toHaveLength(1)
    expect(store.getSnapshot().feed[0]).toMatchObject({ callId: `tc-1`, failed: true })
    store.dispose()
  })
})

// EXP-784: `rate_limit` is the fourth latest-wins slot; an empty/`ok` status
// clears it.
describe(`rate_limit slot (EXP-784)`, () => {
  const rateLimitEvent = (over: Record<string, unknown> = {}) => ({
    t: `activity`,
    event: {
      kind: `rate_limit`,
      status: `allowed_warning`,
      resetsAt: 1_700_000_000_000,
      message: `80% of the 5-hour window`,
      ...over,
    },
  })

  it(`lands in the snapshot as a slot, never a feed row, and clears on ok or empty`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(rateLimitEvent())
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toEqual([])
    expect(store.getSnapshot().rateLimit).toEqual({
      status: `allowed_warning`,
      resetsAt: 1_700_000_000_000,
      message: `80% of the 5-hour window`,
    })
    socket.frame(rateLimitEvent({ status: `rejected`, resetsAt: undefined, message: `  ` }))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().rateLimit).toEqual({ status: `rejected` })
    socket.frame(rateLimitEvent({ status: `ok` }))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().rateLimit).toBeNull()
    socket.frame(rateLimitEvent({ status: `rejected` }))
    socket.frame(rateLimitEvent({ status: `` }))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().rateLimit).toBeNull()
    store.dispose()
  })

  it(`a committed replay repaints the slot from the staged events, or drops it`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(rateLimitEvent({ status: `rejected` }))
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `replayed` } })
    socket.frame(rateLimitEvent())
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().rateLimit?.status).toBe(`allowed_warning`)
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `again` } })
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().rateLimit).toBeNull()
    store.dispose()
  })
})

// A transient API failure is an INLINE row, never the rate-limit slot.
describe(`api_error row`, () => {
  it(`appends a row, drops a blank message and leaves the rateLimit slot alone`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `rate_limit`, status: `allowed_warning` },
    })
    socket.frame({
      t: `activity`,
      event: {
        kind: `api_error`,
        message: `API Error: No response from API`,
        errorType: `timeout`,
      },
    })
    socket.frame({ t: `activity`, event: { kind: `api_error`, message: `   ` } })
    await vi.advanceTimersByTimeAsync(100)
    const { feed, rateLimit } = store.getSnapshot()
    expect(feed).toHaveLength(1)
    expect(feed[0]).toMatchObject({
      kind: `api_error`,
      message: `API Error: No response from API`,
      errorType: `timeout`,
    })
    expect(rateLimit).toEqual({ status: `allowed_warning` })
    store.dispose()
  })

  it(`never opens the rateLimit slot on its own`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `api_error`, message: `Connection lost mid-response` },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().rateLimit).toBeNull()
    expect(store.getSnapshot().feed).toHaveLength(1)
    store.dispose()
  })

  it(`a subagentId scopes the row to that subagent`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `api_error`, message: `ECONNRESET`, subagentId: `sub-1` },
    })
    await vi.advanceTimersByTimeAsync(100)
    const row = store.getSnapshot().feed[0]
    expect(row).toMatchObject({ kind: `api_error`, subagentId: `sub-1` })
    expect(isSubagentScoped(row)).toBe(true)
    store.dispose()
  })
})

// EXP-848: `turn` is the FIFTH latest-wins slot — idle (`ended`) by default so
// nothing pulses before the first edge, and replayed so a late joiner learns it.
// EXP-861: the device-held message queue — a latest-wins slot like the turn.
describe(`queue slot (EXP-861)`, () => {
  const queueEvent = (messages: unknown) => ({
    t: `activity`,
    event: { kind: `queue`, messages, at: 1_700_000_000_000 },
  })

  it(`defaults empty, replaces the whole list, clears on an empty array, never a row`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    expect(store.getSnapshot().queue).toEqual([])
    socket.frame(queueEvent([{ id: `m1`, text: `one` }]))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().queue).toEqual([{ id: `m1`, text: `one` }])
    socket.frame(
      queueEvent([
        { id: `m2`, text: `two` },
        { id: `m3`, text: `three` },
      ])
    )
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().queue).toEqual([
      { id: `m2`, text: `two` },
      { id: `m3`, text: `three` },
    ])
    expect(store.getSnapshot().feed).toEqual([])
    socket.frame(queueEvent([]))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().queue).toEqual([])
    store.dispose()
  })

  it(`EXP-1324: a task keeps its start — the wire's, else its first sight`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    const frame = (startedAt?: number) =>
      socket.frame({
        t: `activity`,
        event: {
          kind: `background_tasks`,
          tasks: [
            { id: `a`, kind: `shell`, description: `Rerun the captures` },
            { id: `b`, kind: `shell`, description: `Watch`, ...(startedAt ? { startedAt } : {}) },
          ],
        },
      })
    frame(1_792_000_000_000)
    await vi.advanceTimersByTimeAsync(100)
    const first = store.getSnapshot().backgroundTasks
    expect(first[1]?.startedAt).toBe(1_792_000_000_000)
    const seen = first[0]?.startedAt
    await vi.advanceTimersByTimeAsync(5_000)
    frame(1_792_000_000_000)
    await vi.advanceTimersByTimeAsync(100)
    // A republish never restarts the clock.
    expect(store.getSnapshot().backgroundTasks[0]?.startedAt).toBe(seen)
    store.dispose()
  })

  it(`an unreadable payload keeps the list standing`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(queueEvent([{ id: `m1`, text: `one` }]))
    socket.frame({ t: `activity`, event: { kind: `queue`, messages: `nope` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().queue).toHaveLength(1)
    store.dispose()
  })

  it(`a frame without messages clears the list, as on iOS and Android`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(queueEvent([{ id: `m1`, text: `one` }]))
    socket.frame({ t: `activity`, event: { kind: `queue` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().queue).toEqual([])
    store.dispose()
  })

  it(`a replay reset clears it`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(queueEvent([{ id: `m1`, text: `one` }]))
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(REPLAY_MAX_MS + 100)
    expect(store.getSnapshot().queue).toEqual([])
    store.dispose()
  })

  it(`a replay that restates the queue lands it`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity_reset` })
    socket.frame(queueEvent([{ id: `m9`, text: `held` }]))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(REPLAY_MAX_MS + 100)
    expect(store.getSnapshot().queue).toEqual([{ id: `m9`, text: `held` }])
    store.dispose()
  })

  it(`the run ending drops it`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(queueEvent([{ id: `m1`, text: `one` }]))
    await vi.advanceTimersByTimeAsync(100)
    store.noteSessionStatus(`ended`)
    socket.frame({ t: `bye`, outcome: `ended` })
    socket.serverClose(1000)
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().queue).toEqual([])
    store.dispose()
  })

  // EXP-866: the view drops the wall the moment a switch is requested.
  it(`clearRateLimit empties the rate_limit slot`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `rate_limit`, status: `rejected`, resetsAt: 1 },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().rateLimit).toMatchObject({ status: `rejected` })
    store.clearRateLimit()
    expect(store.getSnapshot().rateLimit).toBeNull()
    store.dispose()
  })
})

describe(`turn slot (EXP-848)`, () => {
  const turnEvent = (state: string) => ({
    t: `activity`,
    event: { kind: `turn`, state, at: 1_700_000_000_000 },
  })

  it(`defaults to ended, folds both edges as a slot, and never appends a row`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    expect(store.getSnapshot().turnState).toBe(`ended`)
    socket.frame(turnEvent(`started`))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().turnState).toBe(`started`)
    expect(store.getSnapshot().feed).toEqual([])
    socket.frame(turnEvent(`ended`))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().turnState).toBe(`ended`)
    expect(store.getSnapshot().feed).toEqual([])
    store.dispose()
  })

  it(`keeps the current state on an unreadable payload`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(turnEvent(`started`))
    socket.frame(turnEvent(`sideways`))
    socket.frame({ t: `activity`, event: { kind: `turn` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().turnState).toBe(`started`)
    store.dispose()
  })

  it(`an older history page never repaints the slot`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `live` }, seq: 10 })
    socket.frame(turnEvent(`ended`))
    socket.frame({ t: `activity_synced`, truncated: true, firstSeq: 10 })
    await vi.advanceTimersByTimeAsync(100)
    store.loadEarlier()
    const request = JSON.parse(
      socket.sent[socket.sent.length - 1]!
    ) as { requestId: string }
    socket.frame({
      t: `history_chunk`,
      requestId: request.requestId,
      done: true,
      events: [
        { kind: `narration`, text: `older` },
        { kind: `turn`, state: `started` },
      ],
      seqs: [1, 2],
    })
    await vi.advanceTimersByTimeAsync(100)
    // The page DID land (otherwise the assertion below would pass vacuously).
    expect(
      store.getSnapshot().feed.map((item) => (item as { text?: string }).text)
    ).toEqual([`older`, `live`])
    expect(store.getSnapshot().turnState).toBe(`ended`)
    store.dispose()
  })

  it(`a replay repaints the slot, and a replay without one is idle`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(turnEvent(`started`))
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `replayed` } })
    socket.frame(turnEvent(`started`))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().turnState).toBe(`started`)
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `again` } })
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().turnState).toBe(`ended`)
    store.dispose()
  })
})

// EXP-847/846: the two optional fields the reducer stores on its rows — the
// subagent's title and an Exponential MCP tool's result preview.
describe(`subagent title + tool preview (EXP-847/846)`, () => {
  it(`keeps a subagent's title beside its agentType`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `subagent`,
        id: `sub-1`,
        agentType: `general-purpose`,
        title: `  Audit the launcher  `,
        status: `started`,
      },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed[0]).toMatchObject({
      kind: `subagent`,
      agentType: `general-purpose`,
      title: `Audit the launcher`,
    })
    store.dispose()
  })

  it(`folds a tool_update preview onto the tool row, clamped`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `tool`, name: `exponential_issues_create`, id: `call-1` },
    })
    socket.frame({
      t: `activity`,
      event: {
        kind: `tool_update`,
        id: `call-1`,
        status: `completed`,
        preview: {
          identifier: `EXP-848`,
          title: `x`.repeat(250),
          count: 3.4,
          url: `   `,
        },
      },
    })
    await vi.advanceTimersByTimeAsync(100)
    const row = store.getSnapshot().feed[0] as { preview?: Record<string, unknown> }
    expect(row.preview).toEqual({
      identifier: `EXP-848`,
      title: `x`.repeat(200),
      count: 3,
    })
    store.dispose()
  })

  it(`ignores a preview that carried nothing usable`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `tool`, name: `exponential_boards_list`, id: `call-2` },
    })
    socket.frame({
      t: `activity`,
      event: { kind: `tool_update`, id: `call-2`, preview: { count: -1 } },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed[0]).not.toHaveProperty(`preview`)
    store.dispose()
  })
})

// EXP-746: `config_state` and `usage` are latest-wins SLOTS on the snapshot,
// and the two outbound frames that change them are fire-and-forget.
describe(`live config + usage (EXP-746)`, () => {
  const configEvent = (over: Record<string, unknown> = {}) => ({
    t: `activity`,
    event: {
      kind: `config_state`,
      modes: [
        { id: `plan`, label: `Plan` },
        { id: `bypassPermissions`, label: `Build` },
      ],
      currentMode: `plan`,
      commands: [{ name: `review`, description: `Review the diff` }],
      ...over,
    },
  })
  const usageEvent = (over: Record<string, unknown> = {}) => ({
    t: `activity`,
    event: {
      kind: `usage`,
      contextUsed: 124_000,
      contextSize: 200_000,
      costUsd: 1.24,
      ...over,
    },
  })

  it(`config_state lands in the snapshot as a slot, never a feed row`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(configEvent())
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toEqual([])
    expect(store.getSnapshot().config).toEqual({
      options: [],
      modes: [
        { id: `plan`, label: `Plan` },
        { id: `bypassPermissions`, label: `Build` },
      ],
      commands: [{ name: `review`, description: `Review the diff` }],
      currentMode: `plan`,
    })
    store.dispose()
  })

  // EXP-877: the option list rides the same slot — the composer footer's
  // model picker reads it out of the snapshot.
  it(`config_state carries the option list into the snapshot`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(
      configEvent({
        options: [{ id: `model`, label: `Model`, value: `opus` }],
      })
    )
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().config?.options).toEqual([
      { id: `model`, label: `Model`, value: `opus` },
    ])
    store.dispose()
  })

  it(`a newer config_state replaces the whole snapshot`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(configEvent())
    socket.frame(
      configEvent({
        modes: [],
        currentMode: undefined,
        commands: undefined,
      })
    )
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().config).toEqual({
      options: [],
      modes: [],
      commands: [],
    })
    store.dispose()
  })

  it(`a malformed config_state leaves the previous snapshot standing`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(configEvent())
    await vi.advanceTimersByTimeAsync(100)
    const before = store.getSnapshot().config
    socket.frame({ t: `activity`, event: { kind: `config_state` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().config).toBe(before)
    store.dispose()
  })

  it(`usage lands in the snapshot and a zero context size clears it`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(usageEvent())
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().usage).toEqual({
      contextUsed: 124_000,
      contextSize: 200_000,
      costUsd: 1.24,
    })
    expect(store.getSnapshot().feed).toEqual([])
    // "Unknown", not "empty" — a stale meter beside a live run reads as
    // current, so the slot goes rather than standing.
    socket.frame(usageEvent({ contextUsed: 0, contextSize: 0 }))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().usage).toBeNull()
    store.dispose()
  })

  // EXP-1051: the context LAYOUT beside the meter — a slot, never a row, with
  // the `config_state` null rule (the layers do not change mid-conversation).
  const layoutEvent = (over: Record<string, unknown> = {}) => ({
    t: `activity`,
    event: {
      kind: `context_layout`,
      segments: [
        { key: `base`, tokens: 21_000, source: `measured` },
        {
          key: `project`,
          tokens: 9_800,
          source: `estimated`,
          detail: `CLAUDE.md`,
        },
      ],
      ...over,
    },
  })

  it(`context_layout lands in the snapshot as a slot, never a feed row`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(layoutEvent())
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toEqual([])
    expect(store.getSnapshot().contextLayout).toEqual([
      { key: `base`, tokens: 21_000, source: `measured` },
      {
        key: `project`,
        tokens: 9_800,
        source: `estimated`,
        detail: `CLAUDE.md`,
      },
    ])
    // The republish after a `/clear` replaces the whole list.
    socket.frame(
      layoutEvent({
        segments: [{ key: `base`, tokens: 21_000, source: `measured` }],
      })
    )
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().contextLayout).toEqual([
      { key: `base`, tokens: 21_000, source: `measured` },
    ])
    store.dispose()
  })

  it(`a malformed context_layout leaves the previous layout standing`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(layoutEvent())
    await vi.advanceTimersByTimeAsync(100)
    const before = store.getSnapshot().contextLayout
    socket.frame({ t: `activity`, event: { kind: `context_layout` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().contextLayout).toBe(before)
    store.dispose()
  })

  // EXP-1051: the slot belongs to the NEWEST frames — an older page folding
  // its own layout through the reducer would repaint the bar with history.
  it(`an older history page never repaints the context layout`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `live` }, seq: 10 })
    socket.frame(layoutEvent())
    socket.frame({ t: `activity_synced`, truncated: true, firstSeq: 10 })
    await vi.advanceTimersByTimeAsync(100)
    store.loadEarlier()
    const request = JSON.parse(socket.sent[socket.sent.length - 1]!) as {
      requestId: string
    }
    socket.frame({
      t: `history_chunk`,
      requestId: request.requestId,
      done: true,
      events: [
        { kind: `narration`, text: `older` },
        {
          kind: `context_layout`,
          segments: [{ key: `task`, tokens: 600, source: `estimated` }],
        },
      ],
      seqs: [1, 2],
    })
    await vi.advanceTimersByTimeAsync(100)
    // The page DID land (otherwise the assertion below would pass vacuously).
    expect(
      store.getSnapshot().feed.map((item) => (item as { text?: string }).text)
    ).toEqual([`older`, `live`])
    expect(store.getSnapshot().contextLayout?.map((s) => s.key)).toEqual([
      `base`,
      `project`,
    ])
    store.dispose()
  })

  it(`a committed replay that carries neither drops the config and usage slots`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(configEvent())
    socket.frame(usageEvent())
    socket.frame(layoutEvent())
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().config).toBeNull()
    expect(store.getSnapshot().usage).toBeNull()
    expect(store.getSnapshot().contextLayout).toBeNull()
    store.dispose()
  })

  // EXP-772: the mode is the ONLY thing the composer switches now — the
  // `set_config` sender went with the option chips.
  it(`setMode sends one set_mode frame and nothing else`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    const before = socket.sent.length
    expect(store.setMode(`plan`)).toBe(true)
    expect(socket.sent.slice(before)).toEqual([
      JSON.stringify({ t: `set_mode`, id: `plan` }),
    ])
    // Fire-and-forget: no optimistic slot write, the re-emission repaints.
    expect(store.getSnapshot().config).toBeNull()
    store.dispose()
  })

  // EXP-790: the composer's Stop glyph — one bare `interrupt` frame, no
  // local state (the publisher cancels the turn and the feed shows it).
  it(`interrupt sends one interrupt frame and nothing else`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    const before = socket.sent.length
    expect(store.interrupt()).toBe(true)
    expect(socket.sent.slice(before)).toEqual([JSON.stringify({ t: `interrupt` })])
    expect(store.getSnapshot().feed).toEqual([])
    store.dispose()
  })

  it(`interrupt on a closed socket returns false and sends nothing`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.serverClose(1006)
    const before = socket.sent.length
    expect(store.interrupt()).toBe(false)
    expect(socket.sent).toHaveLength(before)
    store.dispose()
  })

  it(`setMode on a closed socket returns false and sends nothing`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.serverClose(1006)
    const before = socket.sent.length
    expect(store.setMode(`plan`)).toBe(false)
    expect(socket.sent).toHaveLength(before)
    store.dispose()
  })

  it(`a future activity kind is still ignored`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `telemetry`, value: 7 } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toEqual([])
    expect(store.getSnapshot().config).toBeNull()
    expect(store.getSnapshot().usage).toBeNull()
    store.dispose()
  })
})

// EXP-656 (natives) → EXP-751 (web): the relay answers EVERY viewer join with
// `activity_reset` + a full replay of the room log, and a publisher reconnect
// fans out the same pair. Applying that literally emptied the feed and then
// painted the rows as they streamed, so a reconnect visibly rebuilt the feed
// and blanked the chips and the usage line until their replayed snapshots
// landed. The replay is staged and swapped in as ONE commit instead. Test
// names mirror Android `SteerConnectionTest` / iOS `SteerReplayStagingTests`.
describe(`replay staging (EXP-751)`, () => {
  const narration = (text: string) => ({
    t: `activity`,
    event: { kind: `narration`, text },
  })
  const configFrame = {
    t: `activity`,
    event: {
      kind: `config_state`,
      modes: [
        { id: `plan`, label: `Plan` },
        { id: `bypassPermissions`, label: `Build` },
      ],
      currentMode: `plan`,
    },
  }
  const usageFrame = {
    t: `activity`,
    event: { kind: `usage`, contextUsed: 10_000, contextSize: 200_000 },
  }
  const questionFrame = {
    t: `activity`,
    event: {
      kind: `question`,
      id: `q1`,
      text: `Approve the plan?`,
      options: [{ label: `Yes`, key: `1` }],
    },
  }
  const texts = (store: SteerSessionStore) =>
    store.getSnapshot().feed.map((item) =>
      item.kind === `narration` || item.kind === `user_message` ? item.text : ``
    )

  /** A live connection with an established feed — the state a reader parked
   *  mid-plan is in when the relay decides to replay at them. */
  async function liveWithFeed() {
    const made = makeStore()
    const socket = await goLive(made.store, made.sockets)
    socket.frame(narration(`original one`))
    await vi.advanceTimersByTimeAsync(100)
    expect(made.store.getSnapshot().feed).toHaveLength(1)
    return { ...made, socket }
  }

  it(`a reset and replay commits once and never shows an empty feed`, async () => {
    const { store, socket } = await liveWithFeed()
    const sizes: number[] = []
    const unsubscribe = store.subscribe(() => {
      sizes.push(store.getSnapshot().feed.length)
    })

    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`replayed one`))
    socket.frame(narration(`replayed two`))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(REPLAY_QUIET_MS * 3)
    unsubscribe()

    // One notify for the whole burst, and never an empty feed in between
    // (which is what repainted the rows one by one).
    expect(sizes).toEqual([2])
    expect(texts(store)).toEqual([`replayed one`, `replayed two`])
    // The replayed prefix keeps its ids, so the React keys still line up.
    expect(store.getSnapshot().feed.map((item) => item.id)).toEqual([0, 1])
    store.dispose()
  })

  it(`the visible feed holds while a replay is staging`, async () => {
    const { store, socket } = await liveWithFeed()
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`replayed one`))
    await vi.advanceTimersByTimeAsync(100)
    // Still the OLD feed: nothing painted until the marker.
    expect(texts(store)).toEqual([`original one`])
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(texts(store)).toEqual([`replayed one`])
    store.dispose()
  })

  it(`a replay with no end marker commits on the quiet timeout`, async () => {
    const { store, socket } = await liveWithFeed()
    // A publisher-driven republish: reset + replay and no `activity_synced`
    // at all (the marker is a JOIN reply), so nothing names a span and the
    // quiet timer commits the full swap.
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`replayed one`))
    await vi.advanceTimersByTimeAsync(100)
    expect(texts(store)).toEqual([`original one`])
    await vi.advanceTimersByTimeAsync(REPLAY_QUIET_MS)
    expect(texts(store)).toEqual([`replayed one`])
    store.dispose()
  })

  it(`events arriving during staging land in the committed feed`, async () => {
    const { store, socket } = await liveWithFeed()
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`replayed one`))
    // A genuinely new event racing the tail of the replay is
    // indistinguishable on the wire — it must not be dropped.
    socket.frame(narration(`live during replay`))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(texts(store)).toEqual([`replayed one`, `live during replay`])
    store.dispose()
  })

  it(`a keepalive ends a staged replay`, async () => {
    const { store, socket } = await liveWithFeed()
    const before = store.getSnapshot()
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`replayed one`))
    await vi.advanceTimersByTimeAsync(100)
    // The relay's own 15s beat proves the burst is over — long before the
    // quiet window would have.
    socket.frame({ t: `keepalive` })
    await vi.advanceTimersByTimeAsync(100)
    expect(texts(store)).toEqual([`replayed one`])
    // Outside a replay a keepalive stays inert: no commit, same snapshot.
    const committed = store.getSnapshot()
    expect(committed).not.toBe(before)
    socket.frame({ t: `keepalive` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot()).toBe(committed)
    store.dispose()
  })

  it(`a never-quiet replay commits at the hard cap`, async () => {
    const { store, socket } = await liveWithFeed()
    socket.frame({ t: `activity_reset` })
    // Quiet can never fire: something arrives every few ms.
    let n = 0
    const pump = setInterval(() => socket.frame(narration(`replayed ${n++}`)), 5)
    await vi.advanceTimersByTimeAsync(REPLAY_MAX_MS - 100)
    expect(texts(store)).toEqual([`original one`])
    await vi.advanceTimersByTimeAsync(200)
    clearInterval(pump)
    const committed = store.getSnapshot().feed.length
    expect(committed).toBeGreaterThan(1)
    expect(texts(store)[0]).toBe(`replayed 0`)
    // …and the stream keeps appending normally afterwards.
    socket.frame(narration(`after the cap`))
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed.length).toBeGreaterThan(committed)
    expect(texts(store).at(-1)).toBe(`after the cap`)
    store.dispose()
  })

  it(`a socket close during staging keeps the visible feed`, async () => {
    const { store, socket } = await liveWithFeed()
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`half delivered`))
    await vi.advanceTimersByTimeAsync(100)
    socket.serverClose(1006)
    await vi.advanceTimersByTimeAsync(REPLAY_MAX_MS + 100)
    // A half-delivered replay is worth less than the last complete picture
    // — the reader keeps what they were reading.
    expect(texts(store)).toEqual([`original one`])
    // EXP-1487: the drop itself redials silently.
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    store.dispose()
  })

  it(`a second reset restarts staging`, async () => {
    const { store, socket } = await liveWithFeed()
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`abandoned`))
    // The publisher republished mid-replay: the first buffer is dead.
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`restarted`))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(texts(store)).toEqual([`restarted`])
    store.dispose()
  })

  it(`the marker commits only while staging`, async () => {
    const { store, socket } = await liveWithFeed()
    const before = store.getSnapshot()
    // An `activity_synced` outside a replay (a relay we joined before the
    // window opened) has nothing to commit — never a feed change.
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toBe(before.feed)
    store.dispose()
  })

  it(`an answer sent during staging keeps its lock`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(questionFrame)
    await vi.advanceTimersByTimeAsync(100)
    const card = store.getSnapshot().feed[0]
    expect(card.kind).toBe(`question`)

    // The replay window is ≤400ms in production — a plan-approval click
    // lands inside it more often than one would like, and its card must
    // not come back unlocked (a double-click would re-answer the ask).
    socket.frame({ t: `activity_reset` })
    await vi.advanceTimersByTimeAsync(100)
    if (card.kind === `question`) store.answerQuestion(card, [`1`], [`Yes`])
    expect(store.getSnapshot().answerStates[`q1`]).toMatchObject({
      status: `sending`,
    })
    socket.frame(questionFrame)
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toHaveLength(1)
    expect(store.getSnapshot().answerStates[`q1`]).toMatchObject({
      status: `sending`,
      labels: [`Yes`],
    })
    store.dispose()
  })

  it(`a lock whose card the replay did not bring back is released`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame(questionFrame)
    await vi.advanceTimersByTimeAsync(100)
    const card = store.getSnapshot().feed[0]
    if (card.kind === `question`) store.answerQuestion(card, [`1`], [`Yes`])
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`no card here`))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().answerStates).toEqual({})
    // …and its ack deadline with it: nothing flips to the retry state later.
    await vi.advanceTimersByTimeAsync(10_000)
    expect(store.getSnapshot().answerStates).toEqual({})
    store.dispose()
  })

  it(`a message sent during staging survives the commit`, async () => {
    const { store, socket } = await liveWithFeed()
    socket.frame({ t: `activity_reset` })
    await vi.advanceTimersByTimeAsync(100)
    // The replay predates this message, so only the local record of it can
    // put it back.
    expect(store.sendMessage(`steered mid-replay`)).toBe(true)
    socket.frame(narration(`replayed one`))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(texts(store)).toEqual([`replayed one`, `steered mid-replay`])
    // Its transcript-derived twin, arriving live later, still dedupes.
    socket.frame({
      t: `activity`,
      event: { kind: `user_message`, text: `steered mid-replay` },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(texts(store)).toEqual([`replayed one`, `steered mid-replay`])
    store.dispose()
  })

  it(`a message the replay carries back is not shown twice`, async () => {
    const { store, socket } = await liveWithFeed()
    socket.frame({ t: `activity_reset` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.sendMessage(`steered mid-replay`)).toBe(true)
    socket.frame(narration(`replayed one`))
    // The desktop published the message before the burst ended.
    socket.frame({
      t: `activity`,
      event: { kind: `user_message`, text: `steered mid-replay` },
    })
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(texts(store)).toEqual([`replayed one`, `steered mid-replay`])
    store.dispose()
  })

  it(`a staged replay re-derives config, usage and the diff on commit`, async () => {
    const { store, socket } = await liveWithFeed()
    socket.frame(configFrame)
    socket.frame(usageFrame)
    socket.frame({ t: `activity`, event: { kind: `diff`, diff: `--- a` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().config).not.toBeNull()

    // Every viewer join triggers a replay: the commit folds from a FRESH
    // state, so the slots must come back off the replayed snapshots in the
    // SAME commit as the rows — never blank in between.
    const seen: Array<[number, string | undefined, number | undefined, string | null]> = []
    const unsubscribe = store.subscribe(() => {
      const snap = store.getSnapshot()
      seen.push([
        snap.feed.length,
        snap.config?.currentMode,
        snap.usage?.contextSize,
        snap.latestDiff,
      ])
    })
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`replayed one`))
    socket.frame({
      t: `activity`,
      event: { kind: `usage`, contextUsed: 20_000, contextSize: 100_000 },
    })
    socket.frame(configFrame)
    socket.frame({ t: `activity`, event: { kind: `diff`, diff: `--- b` } })
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    unsubscribe()
    expect(seen).toEqual([[1, `plan`, 100_000, `--- b`]])

    // A replay that carries none of them leaves the slots empty — they are
    // state derived from the log, not a sticky client cache.
    socket.frame({ t: `activity_reset` })
    socket.frame(narration(`replayed two`))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().config).toBeNull()
    expect(store.getSnapshot().usage).toBeNull()
    expect(store.getSnapshot().latestDiff).toBeNull()
    store.dispose()
  })

  it(`a replayed compaction start re-arms the strip and its backstop`, async () => {
    const { store, socket } = await liveWithFeed()
    const started = (at: number) => ({
      t: `activity`,
      event: { kind: `compaction`, phase: `started`, at },
    })
    socket.frame({ t: `activity_reset` })
    socket.frame(started(Date.now()))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    // The fold re-derived the strip from the replay…
    expect(store.getSnapshot().compacting).not.toBeNull()
    // …and its backstop is measured from the replayed start: one from long
    // ago expires on the next tick instead of running a fresh 3 minutes.
    socket.frame({ t: `activity_reset` })
    socket.frame(started(Date.now() - COMPACTION_TIMEOUT_MS * 2))
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().compacting).toBeNull()
    store.dispose()
  })
})

// EXP-796: "Load earlier" only while there is a socket to ask over — the relay
// keeps a history room lingering after the device's replay so pages keep
// flowing, and once that room really closes the button goes.
describe(`canLoadEarlier needs an open socket (EXP-796)`, () => {
  it(`is true on a truncated live replay and false once the socket closed`, async () => {
    const { store, sockets } = makeStore()
    store.connect()
    await vi.advanceTimersByTimeAsync(0)
    const socket = sockets[0]
    socket.open()
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity`, event: { kind: `narration`, text: `tail` }, seq: 9 })
    socket.frame({ t: `activity_synced`, firstSeq: 9, lastSeq: 9, truncated: true })
    await vi.advanceTimersByTimeAsync(1_000)
    expect(store.getSnapshot().canLoadEarlier).toBe(true)

    // The relay's `bye {outcome:'history'}` then the close: the feed stays,
    // the phase is ended, and there is no socket left to page over.
    store.noteSessionStatus(`ended`)
    socket.frame({ t: `bye`, outcome: `history` })
    socket.serverClose(1000)
    await vi.advanceTimersByTimeAsync(0)
    const snapshot = store.getSnapshot()
    expect(snapshot.phase.kind).toBe(`ended`)
    expect(snapshot.feed).toHaveLength(1)
    expect(snapshot.connected).toBe(false)
    expect(snapshot.canLoadEarlier).toBe(false)
    expect(store.loadEarlier()).toBe(false)
    store.dispose()
  })
})

// ── EXP-850: workflows, background tasks and the turn's numbers ─────────────

describe(`background_tasks (§2)`, () => {
  it(`is a latest-wins slot an empty list closes`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `background_tasks`,
        tasks: [
          {
            id: `b4mwz6csc`,
            kind: `shell`,
            description: `Sleep in the background`,
            toolId: `toolu_01MC`,
          },
        ],
      },
    })
    await vi.advanceTimersByTimeAsync(100)
    // EXP-1324: no wire start = the moment this client first saw it.
    const firstSeen = store.getSnapshot().backgroundTasks[0]?.startedAt
    expect(typeof firstSeen).toBe(`number`)
    expect(store.getSnapshot().backgroundTasks).toEqual([
      {
        id: `b4mwz6csc`,
        kind: `shell`,
        description: `Sleep in the background`,
        toolId: `toolu_01MC`,
        startedAt: firstSeen,
      },
    ])
    // Never a feed row.
    expect(store.getSnapshot().feed).toHaveLength(0)
    socket.frame({
      t: `activity`,
      event: { kind: `background_tasks`, tasks: [] },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().backgroundTasks).toEqual([])
    store.dispose()
  })

  it(`an unreadable payload keeps the list standing`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `background_tasks`,
        tasks: [{ id: `b1`, kind: `shell`, description: `Run it` }],
      },
    })
    socket.frame({ t: `activity`, event: { kind: `background_tasks` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().backgroundTasks).toHaveLength(1)
    store.dispose()
  })
})

describe(`task_list (§2c, EXP-927)`, () => {
  it(`is a latest-wins slot, never a feed row, cleared by a replay reset`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `task_list`,
        entries: [{ content: `Read the issue`, status: `in_progress` }],
      },
    })
    socket.frame({
      t: `activity`,
      event: {
        kind: `task_list`,
        entries: [
          { content: `Read the issue`, status: `completed` },
          { content: `Running the tests`, status: `in_progress` },
        ],
      },
    })
    // An unreadable payload keeps the list standing.
    socket.frame({ t: `activity`, event: { kind: `task_list` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().taskList).toEqual([
      { content: `Read the issue`, status: `completed` },
      { content: `Running the tests`, status: `in_progress` },
    ])
    expect(store.getSnapshot().feed).toHaveLength(0)
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(REPLAY_MAX_MS + 100)
    expect(store.getSnapshot().taskList).toEqual([])
    store.dispose()
  })
})

describe(`workflow cards (§3)`, () => {
  const workflowEvent = (over: Record<string, unknown> = {}) => ({
    kind: `workflow`,
    id: `toolu_w`,
    name: `wire-probe`,
    status: `running`,
    phases: [{ index: 1, title: `Alpha` }],
    agents: [{ index: 1, label: `alpha:one`, state: `running`, agentId: `a1` }],
    ...over,
  })

  it(`patches onto the tool row with the same id, never a second row`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `tool`, name: `Workflow`, id: `toolu_w` },
    })
    socket.frame({ t: `activity`, event: workflowEvent() })
    await vi.advanceTimersByTimeAsync(100)
    const snapshot = store.getSnapshot()
    expect(snapshot.feed).toHaveLength(1)
    expect(snapshot.feed[0]).toMatchObject({
      kind: `tool`,
      callId: `toolu_w`,
      workflowId: `toolu_w`,
    })
    expect(snapshot.workflows.get(`toolu_w`)?.name).toBe(`wire-probe`)
    expect(snapshot.runningWorkflow?.id).toBe(`toolu_w`)
    store.dispose()
  })

  it(`a card that arrives BEFORE its tool row still stamps it`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: workflowEvent() })
    socket.frame({
      t: `activity`,
      event: { kind: `tool`, name: `Workflow`, id: `toolu_w` },
    })
    await vi.advanceTimersByTimeAsync(100)
    const feed = store.getSnapshot().feed
    expect(feed).toHaveLength(1)
    expect(feed[0]).toMatchObject({ workflowId: `toolu_w` })
    store.dispose()
  })

  it(`the row's own settle folds into the card's row`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `tool`, name: `Workflow`, id: `toolu_w` },
    })
    socket.frame({ t: `activity`, event: workflowEvent() })
    socket.frame({
      t: `activity`,
      event: { kind: `tool_update`, id: `toolu_w`, status: `completed` },
    })
    socket.frame({
      t: `activity`,
      event: workflowEvent({ status: `completed`, summary: `All done` }),
    })
    await vi.advanceTimersByTimeAsync(100)
    const snapshot = store.getSnapshot()
    expect(snapshot.feed).toHaveLength(1)
    expect(snapshot.feed[0]).toMatchObject({
      settled: true,
      workflowId: `toolu_w`,
    })
    expect(snapshot.workflows.get(`toolu_w`)?.summary).toBe(`All done`)
    expect(snapshot.runningWorkflow).toBeNull()
    store.dispose()
  })

  it(`latest-wins per id, the newest running one leads`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: workflowEvent() })
    socket.frame({
      t: `activity`,
      event: workflowEvent({ id: `toolu_w2`, name: `second` }),
    })
    socket.frame({
      t: `activity`,
      event: workflowEvent({
        agents: [{ index: 1, label: `alpha:one`, state: `done` }],
      }),
    })
    await vi.advanceTimersByTimeAsync(100)
    const snapshot = store.getSnapshot()
    expect(snapshot.workflows.size).toBe(2)
    expect(snapshot.workflows.get(`toolu_w`)?.agents[0].state).toBe(`done`)
    expect(snapshot.runningWorkflow?.id).toBe(`toolu_w2`)
    store.dispose()
  })

  it(`a replay reset clears the cards, the tasks and the turn numbers`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: workflowEvent() })
    socket.frame({
      t: `activity`,
      event: { kind: `background_tasks`, tasks: [{ id: `b`, kind: `shell`, description: `x` }] },
    })
    socket.frame({
      t: `activity`,
      event: { kind: `turn`, state: `started`, startedAt: 5, tokens: 9 },
    })
    await vi.advanceTimersByTimeAsync(100)
    socket.frame({ t: `activity_reset` })
    socket.frame({ t: `activity_synced` })
    await vi.advanceTimersByTimeAsync(REPLAY_MAX_MS + 100)
    const snapshot = store.getSnapshot()
    expect(snapshot.workflows.size).toBe(0)
    expect(snapshot.backgroundTasks).toEqual([])
    expect(snapshot.turnStartedAt).toBeNull()
    expect(snapshot.turnTokens).toBeNull()
    store.dispose()
  })
})

describe(`subagent edges (§4)`, () => {
  it(`a duplicate edge lands with its workflow id and its sentence`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `subagent`,
        id: `a55b7012793deae02`,
        agentType: `general-purpose`,
        status: `duplicate`,
        detail: `Second copy of slowpoke started while the first is still running (resumed by SendMessage)`,
        title: `slowpoke`,
        workflowId: `toolu_017Lh63mYhRJ3MrA4A1PXytt`,
      },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed[0]).toMatchObject({
      kind: `subagent`,
      status: `duplicate`,
      title: `slowpoke`,
      workflowId: `toolu_017Lh63mYhRJ3MrA4A1PXytt`,
      detail: `Second copy of slowpoke started while the first is still running (resumed by SendMessage)`,
    })
    store.dispose()
  })

  it(`a status this build does not know reads as started`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `subagent`, id: `a1`, agentType: `agent`, status: `resumed` },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed[0]).toMatchObject({ status: `started` })
    store.dispose()
  })
})

describe(`thought rows (EXP-1324)`, () => {
  it(`started opens a row, ended settles it with the duration`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `thought`, id: `t1`, state: `started` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toHaveLength(1)
    expect(store.getSnapshot().feed[0]).toMatchObject({
      kind: `thought`,
      thoughtId: `t1`,
      settled: false,
    })
    socket.frame({
      t: `activity`,
      event: { kind: `thought`, id: `t1`, state: `ended`, durationMs: 5400 },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toHaveLength(1)
    expect(store.getSnapshot().feed[0]).toMatchObject({ settled: true, durationMs: 5400 })
    store.dispose()
  })

  it(`an ended edge without its row is dropped; a turn end settles an open one`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({ t: `activity`, event: { kind: `thought`, id: `gone`, state: `ended` } })
    socket.frame({ t: `activity`, event: { kind: `thought`, id: `t2`, state: `started` } })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed).toHaveLength(1)
    socket.frame({ t: `activity`, event: { kind: `turn`, state: `ended` } })
    await vi.advanceTimersByTimeAsync(100)
    const row = store.getSnapshot().feed[0]
    expect(row).toMatchObject({ kind: `thought`, settled: true })
    expect((row as { durationMs?: number }).durationMs).toBeUndefined()
    store.dispose()
  })

  it(`a subagent edge keeps its stamp for the duration badge`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `subagent`, id: `s1`, agentType: `Explore`, status: `started`, at: 1000 },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed[0]).toMatchObject({ kind: `subagent`, at: 1000 })
    store.dispose()
  })
})

describe(`turn startedAt and tokens (§5)`, () => {
  it(`rides the turn slot and never blanks on a republish`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `turn`, state: `started`, startedAt: 1_000, tokens: 512 },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().turnStartedAt).toBe(1_000)
    expect(store.getSnapshot().turnTokens).toBe(512)
    // A start-only republish keeps the tokens.
    socket.frame({
      t: `activity`,
      event: { kind: `turn`, state: `started`, startedAt: 1_000 },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().turnTokens).toBe(512)
    // A token tick keeps the start.
    socket.frame({
      t: `activity`,
      event: { kind: `turn`, state: `started`, tokens: 900 },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot()).toMatchObject({
      turnStartedAt: 1_000,
      turnTokens: 900,
    })
    store.dispose()
  })

  it(`EXP-1501: writing is the frame's whole state (set, then cleared)`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `turn`,
        state: `started`,
        startedAt: 1_000,
        writing: { tool: `ExitPlanMode`, startedAt: 5_000 },
      },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().turnWriting).toEqual({ tool: `ExitPlanMode`, startedAt: 5_000 })
    // The tool call landed: the next frame carries no writing.
    socket.frame({
      t: `activity`,
      event: { kind: `turn`, state: `started`, startedAt: 1_000, tokens: 900 },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot()).toMatchObject({ turnWriting: null, turnStartedAt: 1_000 })
    store.dispose()
  })

  it(`a NEW start resets the token counter`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `turn`, state: `started`, startedAt: 1_000, tokens: 512 },
    })
    socket.frame({
      t: `activity`,
      event: { kind: `turn`, state: `started`, startedAt: 2_000 },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot()).toMatchObject({
      turnStartedAt: 2_000,
      turnTokens: null,
      turnState: `started`,
    })
    store.dispose()
  })

  it(`the ended edge keeps the numbers (they are what the row last said)`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: { kind: `turn`, state: `started`, startedAt: 1_000, tokens: 512 },
    })
    socket.frame({
      t: `activity`,
      event: { kind: `turn`, state: `ended`, startedAt: 1_000 },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot()).toMatchObject({
      turnState: `ended`,
      turnStartedAt: 1_000,
      turnTokens: 512,
    })
    store.dispose()
  })
})

describe(`wait tool rows (§1)`, () => {
  it(`keeps the wire kind on an ordinary tool row`, async () => {
    const { store, sockets } = makeStore()
    const socket = await goLive(store, sockets)
    socket.frame({
      t: `activity`,
      event: {
        kind: `tool`,
        name: `TaskOutput`,
        detail: `Sleep in the background`,
        id: `toolu_1`,
        toolKind: `wait`,
      },
    })
    await vi.advanceTimersByTimeAsync(100)
    expect(store.getSnapshot().feed[0]).toMatchObject({
      kind: `tool`,
      name: `TaskOutput`,
      toolKind: `wait`,
    })
    store.dispose()
  })
})

// VAPP-33/VAPP-43: the real eNet viewer over a fake carrier, alone (no relay
// leg: when it gives nothing there is NO FEED). The sealed relay fallback is
// lib/enet/steer-feed.test.ts (EXP-1527).
describe(`steer over eNet`, () => {
  function enetStore(answer: (frames: SteerFrame[]) => SteerFrame[] | `fail` | null) {
    const listeners = new Set<(from: string, body: Uint8Array) => void>()
    const gone = new Set<(peer: string) => void>()
    const sent: SteerFrame[][] = []
    const hear = (frames: SteerFrame[]) => {
      const body = encodeSteerEnvelope(`session-1`, frames)
      for (const listener of [...listeners]) listener(`dev`, body)
    }
    const carrier: SteerCarrier = {
      send: async (_to, body) => {
        const frames = parseSteerEnvelope(body)!.frames
        sent.push(frames)
        const reply = answer(frames)
        if (reply === `fail`) throw new Error(`unreachable`)
        if (reply) setTimeout(() => hear(reply), 1)
      },
      allow: () => () => {},
      subscribe: (listener) => {
        listeners.add(listener)
        return () => void listeners.delete(listener)
      },
      onPeerGone: (listener) => {
        gone.add(listener)
        return () => void gone.delete(listener)
      },
    }
    /** EXP-1531: the node's last connection to `peer` closed. */
    const disconnect = (peer: string) => {
      for (const listener of [...gone]) listener(peer)
    }
    const store = createSteerSessionStore(`session-1`, {
      openFeed: async (id) =>
        (await openEnetSteer(id, {
          carrier: async () => carrier,
          forSession: async () => [{ endpointId: `dev`, kind: `desktop` }],
        })) as unknown as WebSocket | null,
    })
    const joins = () => sent.filter((frames) => frames[0]?.t === `join`).length
    return { store, sent, hear, joins, disconnect }
  }
  const replay: SteerFrame[] = [
    { t: `activity_reset` },
    { t: `activity`, seq: 0, event: { kind: `narration`, text: `over enet` } },
    { t: `activity_synced`, firstSeq: 0, lastSeq: 0 },
  ]
  const live = (frames: SteerFrame[]) => (frames[0]?.t === `join` ? replay : null)

  it(`a joined device feeds the store; sends go over eNet`, async () => {
    const { store, sent, hear } = enetStore(live)
    store.connect()
    await vi.advanceTimersByTimeAsync(10)
    await vi.advanceTimersByTimeAsync(REPLAY_QUIET_MS)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().connected).toBe(true)
    expect(store.getSnapshot().feed.map((row) => (row as { text?: string }).text)).toEqual([`over enet`])

    hear([{ t: `activity`, seq: 1, event: { kind: `narration`, text: `live` } }])
    await vi.advanceTimersByTimeAsync(REPLAY_QUIET_MS)
    expect(store.getSnapshot().feed).toHaveLength(2)

    expect(store.sendMessage(`hello`)).toBe(true)
    expect(store.setMode(`plan`)).toBe(true)
    expect(store.interrupt()).toBe(true)
    await vi.advanceTimersByTimeAsync(0)
    expect(sent.slice(1)).toEqual([
      [
        { t: `input`, data: `hello` },
        { t: `input`, data: `\r` },
        { t: `set_mode`, id: `plan` },
        { t: `interrupt` },
      ],
    ])
    store.dispose()
    await vi.advanceTimersByTimeAsync(0)
    expect(sent.at(-1)).toEqual([{ t: `leave` }])
  })

  it(`a device that runs no such session on a live row = starting, redialing`, async () => {
    const { store, joins } = enetStore(() => [{ t: `error`, code: `no_such_session` }])
    store.noteSessionStatus(`running`)
    store.connect()
    await vi.advanceTimersByTimeAsync(10)
    expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
    expect(joins()).toBe(1)
    await vi.advanceTimersByTimeAsync(3_100)
    expect(joins()).toBe(2)
    expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
    store.dispose()
  })

  // steer-enet.json NO FEED (`noFeed` "an idle chat"): a FRESH chat opened
  // on another device before that device claimed it: the idle row's NO FEED
  // keeps redialing on its backoff (never a cached "not publishing") and
  // the first feed is the transcript.
  it(`a fresh chat the device has not claimed yet redials until it publishes`, async () => {
    let claimed = false
    const { store, joins } = enetStore((frames) =>
      frames[0]?.t !== `join` ? null : claimed ? replay : [{ t: `error`, code: `no_such_session` }]
    )
    store.noteSessionStatus(`idle`)
    store.connect()
    await vi.advanceTimersByTimeAsync(10)
    expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
    await vi.advanceTimersByTimeAsync(3_100)
    await vi.advanceTimersByTimeAsync(6_100)
    expect(joins()).toBeGreaterThanOrEqual(3)
    expect(store.getSnapshot().phase).toEqual({ kind: `starting` })
    claimed = true
    await vi.advanceTimersByTimeAsync(12_100 + REPLAY_QUIET_MS)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().feed.map((row) => (row as { text?: string }).text)).toEqual([`over enet`])
    store.dispose()
  })

  it(`no activity_synced within joinTimeoutMs on an ended row = ended, device offline`, async () => {
    const { store, joins } = enetStore(() => null)
    store.noteSessionStatus(`ended`)
    store.noteDeviceLabel(`buildbox`)
    store.connect()
    await vi.advanceTimersByTimeAsync(7_000)
    expect(store.getSnapshot().phase.kind).toBe(`connecting`)
    await vi.advanceTimersByTimeAsync(1_100)
    expect(store.getSnapshot().phase).toEqual({
      kind: `ended`,
      detail: `buildbox is offline. The transcript lives on that machine.`,
    })
    await vi.advanceTimersByTimeAsync(60_000)
    expect(joins()).toBe(1)
    store.dispose()
  })

  // VAPP-43: the device batches the end of a stored replay, so the marker
  // and the `bye` may share ONE envelope; the bye must still end the view.
  it(`a stored replay of an ended row whose bye shares the marker's envelope`, async () => {
    const { store } = enetStore((frames) =>
      frames[0]?.t === `join` ? [...replay, { t: `bye`, outcome: `history` }] : null
    )
    store.noteSessionStatus(`ended`)
    store.connect()
    await vi.advanceTimersByTimeAsync(10 + REPLAY_QUIET_MS)
    expect(store.getSnapshot().phase).toEqual({ kind: `ended`, detail: undefined })
    expect(store.getSnapshot().feed.map((row) => (row as { text?: string }).text)).toEqual([`over enet`])
    store.dispose()
  })

  it(`a lost eNet feed redials silently (phase and feed hold)`, async () => {
    let joins = 0
    const { store } = enetStore((frames) => (frames[0]?.t === `join` && ++joins === 1 ? replay : null))
    store.noteSessionStatus(`running`)
    store.connect()
    await vi.advanceTimersByTimeAsync(10 + REPLAY_QUIET_MS)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    // Silence past staleMs, then a re-join nobody answers.
    await vi.advanceTimersByTimeAsync(75_000 + 8_000 + 10)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().feed).toHaveLength(1)
    expect(store.getSnapshot().connected).toBe(false)
    expect(CLOSE_ENET_LOST).toBe(4901)
    // The redial tries eNet again (unanswered now): no feed on a live row
    // is a failed redial, silent until the LOST BANNER rule (EXP-1487).
    await vi.advanceTimersByTimeAsync(3_100 + 8_000 + 10)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().feed).toHaveLength(1)
    await vi.advanceTimersByTimeAsync(6_100 + 8_000 + 10)
    expect(store.getSnapshot().phase).toEqual({ kind: `closed`, terminal: false })
    expect(store.getSnapshot().feed).toHaveLength(1)
    store.dispose()
  })

  // EXP-1531: eNet killed mid-stream = the node's peerDisconnected, not 75s
  // of silence: the socket drops at once and the store redials silently.
  it(`the device's connection dying mid-stream redials silently and is live again`, async () => {
    const { store, sent, joins, disconnect, hear } = enetStore(live)
    store.noteSessionStatus(`running`)
    store.connect()
    await vi.advanceTimersByTimeAsync(10 + REPLAY_QUIET_MS)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().connected).toBe(true)

    disconnect(`dev`)
    await vi.advanceTimersByTimeAsync(0)
    // Dropped NOW (not after staleMs); the phase and the feed hold, no
    // lost banner, and no leave goes to a dead peer.
    expect(store.getSnapshot().connected).toBe(false)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().feed).toHaveLength(1)
    expect(sent.some((frames) => frames[0]?.t === `leave`)).toBe(false)
    expect(joins()).toBe(1)

    // The backoff redial re-joins over eNet and the feed is live again.
    await vi.advanceTimersByTimeAsync(3_100 + REPLAY_QUIET_MS)
    expect(joins()).toBe(2)
    expect(store.getSnapshot().phase.kind).toBe(`live`)
    expect(store.getSnapshot().connected).toBe(true)
    expect(store.getSnapshot().feed).toHaveLength(1)
    hear([{ t: `activity`, seq: 1, event: { kind: `narration`, text: `after` } }])
    await vi.advanceTimersByTimeAsync(REPLAY_QUIET_MS)
    expect(store.getSnapshot().feed).toHaveLength(2)

    // Another peer going away is none of this feed's business.
    disconnect(`elsewhere`)
    await vi.advanceTimersByTimeAsync(0)
    expect(store.getSnapshot().connected).toBe(true)
    store.dispose()
  })
})
