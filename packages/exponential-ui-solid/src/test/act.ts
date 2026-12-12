// #EXP-2167: React's `act()`, one scope at a time. React keeps ONE act
// scope (a queue + a depth) and restores it when a scope ends; two async
// scopes that end out of order restore a stale queue at depth 1 for good, so
// every later `act()` of the file queues its renders and never flushes them.
// That is what a timed-out test did: vitest moves on while its abandoned
// body is still inside `act(async …)`, the next test's `act` overlapped it,
// and every later React side of the file rendered nothing (one timeout
// under load became 13–800 parity failures). Here every awaited act waits
// for the previous one to end; an act inside an act's callback runs at once
// (React nests those itself). Sync unmounts (`act(() => r.unmount())`) stay
// React's own: a sync scope always ends before the next begins.

import { AsyncLocalStorage } from "node:async_hooks"
import { act as reactAct } from "react"

const inside = new AsyncLocalStorage<true>()
let tail: Promise<unknown> = Promise.resolve()

export function act<T>(callback: () => T | Promise<T>): Promise<Awaited<T>> {
  const scoped = () => inside.run(true, () => reactAct(async () => await callback())) as Promise<Awaited<T>>
  if (inside.getStore()) return scoped()
  const run = tail.then(scoped)
  tail = run.catch(() => {})
  return run
}
