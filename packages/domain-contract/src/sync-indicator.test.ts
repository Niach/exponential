// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/sync-indicator.json" with { type: "json" }
import { syncIndicator, type SyncIndicatorInput } from "./sync-indicator"

describe(`syncIndicator`, () => {
  for (const entry of fixture.cases) {
    test(entry.name, () => expect(syncIndicator(entry.input as SyncIndicatorInput)).toEqual(entry.expected))
  }
})
