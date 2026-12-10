// #EXP-2678 (event core P2, @exp/emcp fixtures/events.json `mcp`): the ONE
// live fan-out of a web node. One LISTEN `events_seq` (P1 NOTIFYs each
// committed row's seq) wakes a serial loop that reads every new row of the
// subscribed teams in ONE batched query (lib/events-feed.ts, below the
// visibility horizon, (tx_id, seq) order) and hands each row to the
// subscriptions whose team, names and filter match (an in-memory index
// team → subscriptions). No subscription holds a DB connection. A 1 s
// tick while any subscription lives covers a NOTIFY that came while an
// older transaction still held the horizon back, and a reconnect.
//
// A subscription joins INSIDE the loop: it first catches up from its own
// cursor to the loop's position, so no row falls between its catch-up and
// the live feed. Rows reach a subscription in order and at most once.
import { eventMatches, positionAfter, type EventFilter, type EventPosition } from "@exp/emcp/events"
import type { Event } from "@/db/schema"
import { EVENTS_SEQ_CHANNEL } from "@/lib/events"
import { eventHorizon, eventPosition, readEventsAfter, readSubscriptionBetween } from "@/lib/events-feed"
import { listenChannel } from "@/lib/pg-listen"

export interface EventSubscription {
  teamIds: readonly string[]
  names: readonly string[]
  filter: EventFilter
  /** Where it resumes (exclusive); advanced as rows are delivered. */
  cursor: EventPosition
  /** Called in order, once per matching row, never concurrently. */
  deliver: (row: Event, position: EventPosition) => void
  /** Called after each pass with the position it is caught up to (heartbeat cursors). */
  advanced?: (position: EventPosition) => void
}

const PAGE = 500
const TICK_MS = 1000
const DEBOUNCE_MS = 20

export class EventDispatcher {
  private readonly subs = new Set<EventSubscription>()
  private readonly byTeam = new Map<string, Set<EventSubscription>>()
  private position: EventPosition | null = null
  private chain: Promise<void> = Promise.resolve()
  private stopListen: (() => void) | null = null
  private tick: ReturnType<typeof setInterval> | null = null
  private pending: ReturnType<typeof setTimeout> | null = null

  constructor(
    private readonly deps: {
      listen?: typeof listenChannel
      horizon?: typeof eventHorizon
      readAfter?: typeof readEventsAfter
      readBetween?: typeof readSubscriptionBetween
    } = {}
  ) {}

  get size(): number {
    return this.subs.size
  }

  /** Adds a subscription (after its catch-up); returns its unsubscribe. */
  async subscribe(sub: EventSubscription): Promise<() => void> {
    this.start()
    await this.serial(async () => {
      if (!this.position) this.position = await (this.deps.horizon ?? eventHorizon)()
      await this.catchUp(sub, this.position)
      this.subs.add(sub)
      for (const teamId of sub.teamIds) {
        let set = this.byTeam.get(teamId)
        if (!set) this.byTeam.set(teamId, (set = new Set()))
        set.add(sub)
      }
    })
    return () => this.remove(sub)
  }

  /** Wakes the loop (a NOTIFY, a test). */
  wake(): void {
    if (this.pending || this.subs.size === 0) return
    this.pending = setTimeout(() => {
      this.pending = null
      void this.serial(() => this.pass())
    }, DEBOUNCE_MS)
    ;(this.pending as { unref?: () => void }).unref?.()
  }

  /** Runs one pass now (tests). */
  flush(): Promise<void> {
    return this.serial(() => this.pass())
  }

  stop(): void {
    this.stopListen?.()
    this.stopListen = null
    if (this.tick) clearInterval(this.tick)
    this.tick = null
    if (this.pending) clearTimeout(this.pending)
    this.pending = null
    this.subs.clear()
    this.byTeam.clear()
    this.position = null
  }

  private remove(sub: EventSubscription): void {
    this.subs.delete(sub)
    for (const teamId of sub.teamIds) {
      const set = this.byTeam.get(teamId)
      set?.delete(sub)
      if (set?.size === 0) this.byTeam.delete(teamId)
    }
    if (this.subs.size === 0) this.stop()
  }

  private start(): void {
    if (!this.stopListen) {
      this.stopListen = (this.deps.listen ?? listenChannel)(EVENTS_SEQ_CHANNEL, () => this.wake(), {
        onReconnect: () => this.wake(),
      })
    }
    if (!this.tick) {
      this.tick = setInterval(() => this.wake(), TICK_MS)
      ;(this.tick as { unref?: () => void }).unref?.()
    }
  }

  private serial(fn: () => Promise<void>): Promise<void> {
    const next = this.chain.then(fn, fn)
    this.chain = next.catch((err) => console.error(`[events-dispatcher]`, err))
    return next
  }

  private async catchUp(sub: EventSubscription, to: EventPosition): Promise<void> {
    const read = this.deps.readBetween ?? readSubscriptionBetween
    while (positionAfter(to, sub.cursor)) {
      const rows = await read(sub.names, sub.filter, sub.teamIds, sub.cursor, to, PAGE)
      for (const row of rows) this.hand(sub, row)
      if (rows.length < PAGE) break
    }
    if (positionAfter(to, sub.cursor)) sub.cursor = to
    sub.advanced?.(sub.cursor)
  }

  private hand(sub: EventSubscription, row: Event): void {
    const position = eventPosition(row)
    if (!positionAfter(position, sub.cursor)) return
    sub.cursor = position
    try {
      sub.deliver(row, position)
    } catch (err) {
      console.error(`[events-dispatcher] deliver failed`, err)
    }
  }

  private async pass(): Promise<void> {
    if (this.subs.size === 0 || !this.position) return
    const read = this.deps.readAfter ?? readEventsAfter
    // The horizon first, the rows below it (events-feed.ts `below`).
    const horizon = await (this.deps.horizon ?? eventHorizon)()
    for (;;) {
      const rows = await read(this.position, [...this.byTeam.keys()], horizon, PAGE)
      for (const row of rows) {
        for (const sub of this.byTeam.get(row.teamId) ?? []) {
          if (eventMatches(row, sub.names, sub.filter)) this.hand(sub, row)
        }
        this.position = eventPosition(row)
      }
      if (rows.length < PAGE) break
    }
    // Everything below the horizon is read: the position (and every
    // subscription's cursor) passes the rows no filter wanted.
    if (positionAfter(horizon, this.position)) this.position = horizon
    for (const sub of this.subs) {
      if (positionAfter(this.position, sub.cursor)) sub.cursor = this.position
      sub.advanced?.(sub.cursor)
    }
  }
}

/** The node's one dispatcher. */
export const eventDispatcher = new EventDispatcher()
