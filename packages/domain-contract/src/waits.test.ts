// #EXP-2443: the fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/waits.json" with { type: "json" }
import { waitsSurface, waitsView, type WaitsInput, type WaitsSurfaceOptions } from "./waits"

describe(`waitsView`, () => {
  for (const entry of fixture.cases) {
    test(entry.name, () => {
      expect(waitsView(entry.input as WaitsInput)).toEqual(entry.expected as never)
    })
  }
})

describe(`waitsSurface`, () => {
  for (const entry of fixture.surfaceCases) {
    test(entry.name, () => {
      const input = fixture.cases.find((c) => c.name === entry.case)!.input as WaitsInput
      expect(waitsSurface(waitsView(input)!, entry.options as WaitsSurfaceOptions)).toEqual(entry.expected as never)
    })
  }
})
