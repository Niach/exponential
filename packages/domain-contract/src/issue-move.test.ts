import { describe, expect, test } from "bun:test"
import { ISSUE_MOVE_CASES, ISSUE_MOVE_REFUSALS, issueMovePlan } from "./issue-move"

describe(`issue-move.json`, () => {
  for (const entry of ISSUE_MOVE_CASES) {
    test(entry.name, () => {
      expect(issueMovePlan(entry.input)).toEqual(entry.expected)
    })
  }

  test(`every refusal a case names has words`, () => {
    for (const entry of ISSUE_MOVE_CASES) {
      if (entry.expected.refusal) expect(ISSUE_MOVE_REFUSALS[entry.expected.refusal]).toBeTruthy()
    }
  })
})
