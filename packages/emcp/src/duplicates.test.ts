// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/duplicates.json" with { type: "json" }
import { duplicateCommentBody, duplicateRefusal, duplicateVerdict } from "./duplicates"

describe(`duplicateVerdict`, () => {
  for (const entry of fixture.verdictCases) {
    test(entry.name, () => {
      const verdict = duplicateVerdict({ neighbours: entry.neighbours, force: entry.force, duplicateOf: entry.duplicateOf })
      expect({ action: verdict.action, similar: verdict.similar?.map((n) => n.identifier) ?? null }).toEqual(entry.expected as never)
    })
  }
})

describe(`duplicateRefusal`, () => {
  for (const entry of fixture.refusalCases) {
    test(entry.expected.split(`\n`)[1]!, () => expect(duplicateRefusal(entry.neighbours)).toBe(entry.expected))
  }
})

describe(`duplicateCommentBody`, () => {
  for (const entry of fixture.commentCases) {
    test(JSON.stringify(entry.description), () => expect(duplicateCommentBody(entry.title, entry.description)).toBe(entry.expected))
  }
})
