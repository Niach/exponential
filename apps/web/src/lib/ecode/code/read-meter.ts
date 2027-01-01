// #EXP-2866: where a check's time goes. The reads under `ReadMeter.run` say
// what they wait for; the check's event carries the sums (numbers only), so
// a slow check names its cause. Read them in this order: `lag` first, as a
// blocked process makes every open wait look long; then the waits; what
// `any` leaves of the check's time is its own work.
import { AsyncLocalStorage } from "node:async_hooks"

/** `packs` = the repository's pack list and `index` = a stored pack index
 *  read or written, both in the database (a free connection included); `build` = an index
 *  built from the whole pack; `joined` = an index another read was already
 *  loading or building (a push's: a build); `storage` = bytes from the bucket (its retries
 *  included); `turn` = letting other work run. They can overlap. */
export type WaitKind = `packs` | `index` | `build` | `joined` | `storage` | `turn`

/** `ms` = the time at least one such wait was open, `n` = how many there
 *  were, `max` = the longest. `any` = a wait of any kind; `lag` = the
 *  process was blocked (by anyone's work, the check's too), so nothing could
 *  go on: a wait really took at least its `ms` minus `lag`. */
export type Waits = Partial<Record<WaitKind | `any` | `lag`, { ms: number; n: number; max: number }>>

/** How often the meter asks for a turn, and the delay it calls a block
 *  (coarser, a process busy with 25 ms pieces of work would show none). */
const LAG_TICK_MS = 5
const LAG_MIN_MS = 2

class Sum {
  private ms = 0
  private n = 0
  private max = 0
  private since = 0
  private readonly open = new Set<{ at: number }>()

  start(at: number): (now: number) => void {
    const wait = { at }
    if (this.open.size === 0) this.since = at
    this.open.add(wait)
    this.n += 1
    return (now) => {
      if (!this.open.delete(wait)) return
      this.max = Math.max(this.max, now - wait.at)
      if (this.open.size === 0) this.ms += now - this.since
    }
  }

  add(ms: number): void {
    this.ms += ms
    this.n += 1
    this.max = Math.max(this.max, ms)
  }

  /** A wait still open (a check out of time) counts up to `now`. */
  report(now: number): { ms: number; n: number; max: number } {
    const max = [...this.open].reduce((most, wait) => Math.max(most, now - wait.at), this.max)
    return { ms: Math.round(this.ms + (this.open.size > 0 ? now - this.since : 0)), n: this.n, max: Math.round(max) }
  }
}

const current = new AsyncLocalStorage<ReadMeter>()

export class ReadMeter {
  private readonly sums = new Map<keyof Waits, Sum>()

  constructor(private readonly now: () => number = () => performance.now()) {}

  private sum(kind: keyof Waits): Sum {
    let sum = this.sums.get(kind)
    if (!sum) this.sums.set(kind, (sum = new Sum()))
    return sum
  }

  /** Every `waiting` inside `work`, however deep, counts here. */
  async run<T>(work: () => Promise<T>): Promise<T> {
    let due = this.now() + LAG_TICK_MS
    const tick = () => {
      const late = this.now() - due
      if (late > LAG_MIN_MS) this.sum(`lag`).add(late)
      due = this.now() + LAG_TICK_MS
    }
    const timer = setInterval(tick, LAG_TICK_MS)
    try {
      return await current.run(this, work)
    } finally {
      clearInterval(timer)
      // A block that ended just now: its tick has not run yet.
      tick()
    }
  }

  start(kind: WaitKind): () => void {
    const at = this.now()
    const ends = [this.sum(kind).start(at), this.sum(`any`).start(at)]
    return () => {
      const now = this.now()
      for (const end of ends) end(now)
    }
  }

  /** The sums so far. */
  report(): Waits {
    const now = this.now()
    return Object.fromEntries([...this.sums].map(([kind, sum]) => [kind, sum.report(now)]))
  }
}

/** `work`, counted as a wait when a meter runs. */
export async function waiting<T>(kind: WaitKind, work: () => Promise<T>): Promise<T> {
  const done = current.getStore()?.start(kind)
  try {
    return await work()
  } finally {
    done?.()
  }
}
