import { describe, expect, it } from "vitest"
import fixture from "@exp/domain-contract/fixtures/board-flow.json"
import { boardFlowTree } from "@/lib/board-flow-view"

// #EXP-2583: the reference builder replays the fixture's trees node for node.
describe(`boardFlowTree`, () => {
  for (const entry of fixture.viewCases) {
    it(entry.name, () => expect(boardFlowTree(entry.flow, entry.weeks, entry.phone)).toEqual(entry.tree))
  }
})
