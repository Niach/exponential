// #EXP-2582: the device job queue (fixtures/lanes.json). Pure; the daemon
// hosts it (crate `eagent` replays the same cases), `scripts/lanes/lane.sh`
// is its thin client, and the server fires a granted session's `lane:<class>`
// watch (wakeups.json).

import lanes from "../fixtures/lanes.json" with { type: "json" }

export { lanes }

export type LaneClass = `ios` | `android` | `heavy` | `light`

/** The classes in the order a tick grants them (rules.classes). */
export const LANE_CLASSES = lanes.rules.classes as readonly LaneClass[]

export interface LaneConfig {
  /** Slots per class (a device's `lane-slots`, else the defaults). */
  slots: Record<LaneClass, number>
  /** Below this many free GB on the build disk, an ask is refused. */
  minFreeGb: number
  /** A class waits while MemAvailable is under this (null = never). */
  minAvailableGb: Record<LaneClass, number | null>
  /** A holder past this many seconds is ended for the next waiter (null = never). */
  maxHoldSeconds: Record<LaneClass, number | null>
}

export interface LaneJob {
  id: string
  class: LaneClass
  /** The session the job runs for (null = a person's shell). */
  sessionId: string | null
  owner: string
  pid: number
}

export interface LaneHolder extends LaneJob {
  slot: number
  since: number
}

export interface LaneWaiter extends LaneJob {
  ticket: number
  since: number
}

export interface LaneState {
  next: number
  holders: LaneHolder[]
  waiters: LaneWaiter[]
}

/** What the device reads each tick: MemAvailable, free GB on the build
 *  disk, whether its session slice is at `memory.high`, and the live pids. */
export interface LaneDevice {
  availableGb: number
  freeGb: number
  memoryHigh: boolean
  alive: readonly number[]
}

export type LaneEvent =
  | { kind: `ask`; at: number; job: LaneJob; device: LaneDevice }
  | { kind: `release`; at: number; jobId: string; device: LaneDevice }
  | { kind: `tick`; at: number; device: LaneDevice }

export type LaneEffect =
  | { kind: `grant`; jobId: string; class: LaneClass; slot: number }
  | { kind: `wake`; sessionId: string; watch: string }
  | { kind: `end`; jobId: string; why: `overdue` | `dead` }
  | { kind: `refused`; jobId: string; why: `disk` }

export type Saturated = `disk` | `memory` | null

export interface LaneStep {
  state: LaneState
  effects: LaneEffect[]
  /** `ask` only: granted at once, queued (with its place, 1 = next), or refused. */
  result?: { granted: true } | { queued: number } | { refused: `disk` }
  saturated: Saturated
}

export const EMPTY_LANES: LaneState = { next: 1, holders: [], waiters: [] }

/** The default config (rules.defaults). */
export const DEFAULT_LANE_CONFIG = lanes.rules.defaults as LaneConfig

/** `saturatedCases`: why the device takes no new session start, or null.
 *  The disk first (a full disk takes the desktop with it). */
export function saturated(device: Pick<LaneDevice, `freeGb` | `memoryHigh`>, config: LaneConfig = DEFAULT_LANE_CONFIG): Saturated {
  if (device.freeGb < config.minFreeGb) return `disk`
  if (device.memoryHigh) return `memory`
  return null
}

/** Whether `klass` may take a slot now: memory admits it (ios always; the
 *  others not while the slice is at memory.high, nor under their floor). */
function admits(klass: LaneClass, device: LaneDevice, config: LaneConfig): boolean {
  const floor = config.minAvailableGb[klass]
  if (floor === null) return true
  return !device.memoryHigh && device.availableGb >= floor
}

function freeSlot(state: LaneState, klass: LaneClass, config: LaneConfig): number | null {
  const taken = new Set(state.holders.filter((holder) => holder.class === klass).map((holder) => holder.slot))
  for (let slot = 1; slot <= config.slots[klass]; slot++) if (!taken.has(slot)) return slot
  return null
}

/** Drop the dead, end the overdue holders a waiter is queued behind, then
 *  grant every class's queue head in ticket order while a slot is free and
 *  memory admits it. A head that cannot go blocks its class (#EXP-2055: no
 *  one overtakes). A grant to a queued job with a session wakes it. */
function settle(state: LaneState, at: number, device: LaneDevice, config: LaneConfig, effects: LaneEffect[]): LaneState {
  const alive = new Set(device.alive)
  let holders = state.holders.filter((holder) => {
    if (alive.has(holder.pid)) return true
    effects.push({ kind: `end`, jobId: holder.id, why: `dead` })
    return false
  })
  let waiters = state.waiters.filter((waiter) => alive.has(waiter.pid))
  holders = holders.filter((holder) => {
    const max = config.maxHoldSeconds[holder.class]
    const queued = waiters.some((waiter) => waiter.class === holder.class)
    if (max === null || !queued || at - holder.since < max * 1000) return true
    effects.push({ kind: `end`, jobId: holder.id, why: `overdue` })
    return false
  })
  let next: LaneState = { next: state.next, holders, waiters }
  for (const klass of LANE_CLASSES) {
    for (;;) {
      const head = next.waiters.filter((waiter) => waiter.class === klass).sort((a, b) => a.ticket - b.ticket)[0]
      if (!head || !admits(klass, device, config)) break
      const slot = freeSlot(next, klass, config)
      if (slot === null) break
      const { ticket: _ticket, since: _since, ...job } = head
      next = {
        ...next,
        holders: [...next.holders, { ...job, slot, since: at }],
        waiters: next.waiters.filter((waiter) => waiter.id !== head.id),
      }
      effects.push({ kind: `grant`, jobId: head.id, class: klass, slot })
      if (head.sessionId) effects.push({ kind: `wake`, sessionId: head.sessionId, watch: `lane:${klass}` })
    }
  }
  return next
}

/** One event against the queue. */
export function reduceLanes(state: LaneState, event: LaneEvent, config: LaneConfig = DEFAULT_LANE_CONFIG): LaneStep {
  const effects: LaneEffect[] = []
  if (event.kind === `ask`) {
    if (event.device.freeGb < config.minFreeGb) {
      effects.push({ kind: `refused`, jobId: event.job.id, why: `disk` })
      return { state, effects, result: { refused: `disk` }, saturated: saturated(event.device, config) }
    }
    // Queued behind whoever waits already, then settled with the rest: a
    // waiter it joins may end an overdue holder, and it may go at once.
    const queued: LaneState = {
      ...state,
      next: state.next + 1,
      waiters: [...state.waiters, { ...event.job, ticket: state.next, since: event.at }],
    }
    const settled = settle(queued, event.at, event.device, config, effects)
    const waiting = settled.waiters.filter((waiter) => waiter.class === event.job.class)
    const place = waiting.findIndex((waiter) => waiter.id === event.job.id) + 1
    return {
      state: settled,
      // The asker hears its grant in the answer, never as a wake.
      effects: effects.filter((effect) => !(effect.kind === `wake` && place === 0 && effect.sessionId === event.job.sessionId && effect.watch === `lane:${event.job.class}`)),
      result: place === 0 ? { granted: true } : { queued: place },
      saturated: saturated(event.device, config),
    }
  }
  let base = state
  if (event.kind === `release`) {
    base = {
      ...state,
      holders: state.holders.filter((holder) => holder.id !== event.jobId),
      waiters: state.waiters.filter((waiter) => waiter.id !== event.jobId),
    }
  }
  const next = settle(base, event.at, event.device, config, effects)
  return { state: next, effects, saturated: saturated(event.device, config) }
}
