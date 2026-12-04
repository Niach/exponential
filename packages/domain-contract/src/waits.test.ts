// #EXP-2443: the fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/waits.json" with { type: "json" }
import { waitsView, type WaitsInput } from "./waits"

describe(`waitsView`, () => {
  for (const entry of fixture.cases) {
    test(entry.name, () => {
      expect(waitsView(entry.input as WaitsInput)).toEqual(entry.expected as never)
    })
  }
})
