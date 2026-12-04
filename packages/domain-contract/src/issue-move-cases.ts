// #EXP-2422: the replay case lists of fixtures/issue-move.json (tests only: the app
// imports the runtime slice, which has no case lists).
import fixture from "../fixtures/issue-move.json" with { type: "json" }
import type { IssueMoveInput, IssueMovePlan } from "./issue-move"

export const ISSUE_MOVE_CASES = fixture.cases as {
  name: string
  input: IssueMoveInput
  expected: IssueMovePlan
}[]
