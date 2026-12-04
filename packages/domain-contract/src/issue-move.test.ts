import { describe, expect, test } from "bun:test"
import { ISSUE_MOVE_CASES } from "./issue-move-cases"
import {
  ISSUE_MOVE_LINK_CASES,
  ISSUE_MOVE_PEOPLE_CASES,
  ISSUE_MOVE_REFUSALS,
  issueMovePlan,
  movedIssueId,
  movedPeople,
} from "./issue-move"

describe(`issue-move.json`, () => {
  for (const entry of ISSUE_MOVE_CASES) {
    test(entry.name, () => {
      expect(issueMovePlan(entry.input)).toEqual(entry.expected)
    })
  }

  for (const { name, expected, ...input } of ISSUE_MOVE_LINK_CASES) {
    test(`link: ${name}`, () => expect(movedIssueId(input)).toBe(expected))
  }

  for (const entry of ISSUE_MOVE_PEOPLE_CASES) {
    test(`people: ${entry.name}`, () => expect(movedPeople(entry.events)).toEqual(entry.expected))
  }

  test(`every refusal a case names has words`, () => {
    for (const entry of ISSUE_MOVE_CASES) {
      if (entry.expected.refusal) expect(ISSUE_MOVE_REFUSALS[entry.expected.refusal]).toBeTruthy()
    }
  })
})
