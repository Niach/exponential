// EXP-1275: the mark's timeline is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/feedback-states.json" with { type: "json" }
import { markBladeEdges, markBladeSpan } from "./feedback-mark"

describe(`markBladeSpan`, () => {
  test(`the loop starts and ends on the track alone`, () => {
    expect([0, 1].map((i) => markBladeSpan(i, 0.9999))).toEqual([null, [1, 1]])
    expect([0, 1].map((i) => markBladeSpan(i, 0))).toEqual([[0, 0], null])
    expect(markBladeSpan(2, 0.5)).toBeNull()
  })

  test(`a blade runs from its foot to its tip`, () => {
    expect(markBladeEdges(0, 0)).toEqual({ inner: [4, 42], outer: [4, 62] })
    expect(markBladeEdges(1, 1)).toEqual({ inner: [66, 13], outer: [96, 3] })
  })

  for (const entry of fixture.mark.cases) {
    test(`phase ${entry.phase}`, () => {
      expect([0, 1].map((i) => markBladeSpan(i, entry.phase))).toEqual(entry.spans as never)
    })
  }
})
