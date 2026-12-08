// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/board-flow.json" with { type: "json" }
import { boardFlow, type FlowIssue } from "./board-flow"

describe(`boardFlow`, () => {
  for (const entry of fixture.cases) {
    test(entry.name, () => expect(boardFlow(entry.issues as FlowIssue[], entry.now, entry.weeks)).toEqual(entry.expected))
  }
})
