// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/issue-origin.json" with { type: "json" }
import { issueCreatedVia, type IssueOriginInput } from "./issue-origin"

describe(`issueCreatedVia`, () => {
  for (const entry of fixture.cases) {
    test(entry.name, () => expect(issueCreatedVia(entry.input as IssueOriginInput)).toBe(entry.expected as never))
  }
})
