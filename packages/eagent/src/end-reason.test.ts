// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/end-reasons.json" with { type: "json" }
import { sessionEndReason, type EndReasonInput } from "./end-reason"

describe(`sessionEndReason`, () => {
  for (const entry of fixture.cases) {
    test(entry.name, () => expect(sessionEndReason(entry.input as EndReasonInput)).toBe(entry.expected as never))
  }
})
