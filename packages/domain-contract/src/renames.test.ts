// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/renames.json" with { type: "json" }
import { boardForSlug, currentIdentifier, normalizePrefix, slugDraft, slugSuggestion, validSlug } from "./renames"

describe(`renames`, () => {
  for (const c of fixture.suggestCases) test(`suggest: ${c.name}`, () => expect(slugSuggestion(c.input)).toBe(c.slug))
  for (const c of fixture.draftCases) test(`draft: ${c.name}`, () => expect(slugDraft(c.input)).toBe(c.draft))
  for (const c of fixture.slugCases) test(`slug: ${c.name}`, () => expect(validSlug(c.input)).toBe(c.valid))
  for (const c of fixture.prefixCases) test(`prefix: ${c.name}`, () => expect(normalizePrefix(c.input)).toBe(c.prefix))
  for (const c of fixture.boardSlugCases)
    test(`board slug: ${c.name}`, () => expect(boardForSlug(c.slug, c.boards)?.id ?? null).toBe(c.board))
  for (const c of fixture.identifierCases)
    test(`identifier: ${c.name}`, () => expect(currentIdentifier(c.identifier, c.boards)).toBe(c.current))
})
