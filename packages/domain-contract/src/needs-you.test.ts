// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/needs-you.json" with { type: "json" }
import { needsYou } from "./needs-you"

describe(`needsYou`, () => {
  for (const entry of [...fixture.cases, ...fixture.prCases]) {
    test(entry.name, () => {
      expect(needsYou(entry.input as never)).toEqual(entry.expected as never)
    })
  }
})

// #EXP-2765: the specimen's held-PR row is the server's held card, as the
// fold draws a question row: its title is `heldCard`'s question.
test(`the specimen's held row is a held card's question row`, async () => {
  const { heldCard } = await import(`./merge-train`)
  const row = fixture.specimen.heldCard
  const card = heldCard({ pullRequestId: `pr14`, number: 14, title: `Palette tokens for the chat list`, reason: `person`, note: null })
  expect(row.title).toBe(card.question)
  expect(row.kind).toBe(`question`)
  expect(Date.parse(row.createdAt)).toBeLessThan(Math.min(...fixture.cases[1]!.expected.map((r) => Date.parse(r.createdAt))))
})
