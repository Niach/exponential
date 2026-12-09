// EXP-1240: the fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/work-card.json" with { type: "json" }
import { workCard, workCardHold, workCardRowsHeight, workDurationLong, workDurationShort, type WorkCardInput } from "./work-card"

describe(`workCard`, () => {
  test(`durations`, () => {
    expect(workDurationShort(42_000)).toBe(`42s`)
    expect(workDurationShort(48 * 60_000)).toBe(`48m`)
    expect(workDurationShort(72 * 60_000)).toBe(`1h 12m`)
    expect(workDurationShort(120 * 60_000)).toBe(`2h`)
    expect(workDurationLong(509_000)).toBe(`8m 29s`)
    expect(workDurationLong(72 * 60_000)).toBe(`1h 12m`)
  })

  test(`the fixture covers all three kinds`, () => {
    const kinds = new Set(fixture.cases.map((entry) => entry.input.kind))
    expect([...kinds].sort()).toEqual([`subagent`, `tasks`, `workflow`])
  })

  for (const entry of fixture.cases) {
    test(entry.name, () => {
      expect(workCard(entry.input as WorkCardInput)).toEqual(entry.expected as never)
    })
  }

  test(`#EXP-2630: the hold keeps the tallest rows of a run, side by side phases too`, () => {
    const agent = (index: number, phaseIndex: number, state: string) => ({ index, phaseIndex, state })
    const input = (agents: ReturnType<typeof agent>[], status = `running`): WorkCardInput => ({
      kind: `workflow`,
      name: `w`,
      status,
      phases: [
        { index: 1, title: `A` },
        { index: 2, title: `B` },
      ],
      agents,
    })
    // A and B running side by side: 2 rows + 3 lanes.
    const both = workCard(input([agent(1, 1, `running`), agent(2, 1, `running`), agent(3, 2, `running`)]))
    expect(workCardRowsHeight(both)).toBe(2 * 32 + 3 * 28)
    const held = workCardHold(0, both)
    expect(held).toBe(2 * 32 + 3 * 28)
    // A done (folded): the model keeps the bigger phase's lanes only, the
    // hold keeps both.
    const folded = workCard(input([agent(1, 1, `done`), agent(2, 1, `done`), agent(3, 2, `running`)]))
    expect(workCardRowsHeight(folded) + folded.reserve).toBe(2 * 32 + 2 * 28)
    expect(workCardHold(held, folded)).toBe(held)
    // Settled: nothing held.
    expect(workCardHold(held, workCard(input([agent(1, 1, `done`), agent(2, 1, `done`), agent(3, 2, `done`)], `completed`)))).toBe(0)
    expect(workCardHold(50, workCard({ kind: `tasks`, tasks: [] }))).toBe(0)
  })
})
