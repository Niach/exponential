// The fixture is the contract; the server replays it through these.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/events.json" with { type: "json" }
import { emitsSessionEnded, eventAbout, issueUpdatedDiff } from "./events"

describe(`eventAbout`, () => {
  for (const entry of fixture.subjectCases) {
    test(entry.name, () =>
      expect(eventAbout(entry.input.name, entry.input.payload as Record<string, unknown>)).toEqual(entry.expected)
    )
  }
})

describe(`issueUpdatedDiff`, () => {
  for (const entry of fixture.issueUpdatedCases) {
    test(entry.name, () =>
      expect(
        issueUpdatedDiff(entry.input.before as Record<string, unknown>, entry.input.after as Record<string, unknown>)
      ).toEqual(entry.expected as never)
    )
  }
  test(`a Date and its ISO string are the same instant`, () => {
    const at = new Date(`2026-12-24T00:00:00.000Z`)
    expect(issueUpdatedDiff({ dueDate: at }, { dueDate: at.toISOString() })).toBeNull()
  })
})

describe(`emitsSessionEnded`, () => {
  for (const entry of fixture.sessionEndedCases) {
    test(entry.name, () => expect(emitsSessionEnded(entry.input)).toBe(entry.expected))
  }
})
