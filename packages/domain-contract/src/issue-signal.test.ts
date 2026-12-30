import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/issue-signal.json" with { type: "json" }
import { issueChatAsk, issueSignals } from "./issue-signal"

describe(`issue signal (#EXP-2974)`, () => {
  for (const entry of fixture.cases) {
    test(entry.name, () => {
      expect(issueSignals(entry.input as never)).toEqual(entry.expected as never)
    })
  }
  for (const entry of fixture.chatCases) {
    test(`chip: ${entry.name}`, () => {
      expect(issueChatAsk(entry.waiting as never, entry.rootId, entry.title)).toEqual(entry.expected as never)
    })
  }
})
