import { describe, expect, it } from "vitest"
import { planTrainRefSweep, SWEEP_MAX_LIMIT, SWEEP_MIN_AGE_MS, type TrainRefEntry } from "./sweep-train-refs"

// #EXP-2334: the backlog sweep never touches a running train: live ids and
// young refs stay, undated ones too; bounded, oldest first.

const now = new Date(`2026-12-03T12:00:00Z`)
const hoursAgo = (h: number) => new Date(now.getTime() - h * 3_600_000)
const ref = (id: string, h: number | null): TrainRefEntry => ({ name: `exp-train/${id}`, committedAt: h === null ? null : hoursAgo(h) })

describe(`planTrainRefSweep`, () => {
  it(`keeps live trains, young and undated refs and anything not a train ref; deletes the rest oldest first`, () => {
    const plan = planTrainRefSweep(
      [ref(`a`, 30), ref(`live`, 400), ref(`b`, 900), ref(`young`, 5), ref(`undated`, null), { name: `exp-train/x/y`, committedAt: hoursAgo(99) }, { name: `exp/x`, committedAt: hoursAgo(99) }],
      { now, live: new Set([`live`]) }
    )
    expect(plan.remove.map((r) => r.name)).toEqual([`exp-train/b`, `exp-train/a`])
    expect(plan.kept.map((k) => [k.ref.name, k.reason])).toEqual([
      [`exp-train/live`, `live`],
      [`exp-train/young`, `young`],
      [`exp-train/undated`, `undated`],
      [`exp-train/x/y`, `not_a_train`],
      [`exp/x`, `not_a_train`],
    ])
    expect(plan.more).toBe(0)
  })

  it(`is bounded: at most the limit (capped), the rest counted for the next run`, () => {
    const refs = Array.from({ length: 700 }, (_, i) => ref(`t${i}`, 100 + i))
    const plan = planTrainRefSweep(refs, { now, live: new Set(), limit: 3 })
    expect(plan.remove.map((r) => r.name)).toEqual([`exp-train/t699`, `exp-train/t698`, `exp-train/t697`])
    expect(plan.more).toBe(697)
    expect(planTrainRefSweep(refs, { now, live: new Set(), limit: 10_000 }).remove).toHaveLength(SWEEP_MAX_LIMIT)
  })

  it(`refuses an age guard shorter than a run could last`, () => {
    expect(() => planTrainRefSweep([], { now, live: new Set(), minAgeMs: 3_600_000 })).toThrow(/age guard/)
    // The default guard is 4× the worker's run timeout (6 h).
    expect(SWEEP_MIN_AGE_MS).toBe(4 * 6 * 3_600_000)
  })
})
