import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/transport-errors.json" with { type: "json" }
import { answerOutcome, transportKind, type TransportFailure } from "./transport-errors"

describe(`transport-errors.json`, () => {
  for (const c of fixture.kindCases) {
    test(`${c.failure}, ${c.online ? `online` : `no network`}`, () =>
      expect(transportKind(c.failure as TransportFailure, c.online)).toBe(c.kind as never))
  }
  for (const c of fixture.outcomeCases) {
    test(`outcome: ${c.name}`, () => expect(answerOutcome(c)).toBe(c.outcome as never))
  }
})
