// #EXP-2224: fixtures/code-language.json + fixtures/search-match.json
// replay (eui-core replays them in tests/code_view_fixtures.rs).
import { describe, expect, test } from "bun:test"
import languageFixture from "../fixtures/code-language.json" with { type: "json" }
import searchFixture from "../fixtures/search-match.json" with { type: "json" }
import coreCatalog from "../catalog/core.catalog.json" with { type: "json" }
import { codeBlockLanguage, codeLanguageForPath, CODE_LANGUAGE_NAMES } from "./code"
import { fuzzyRanges } from "./highlight"

describe(`#EXP-2224 fixtures/code-language.json`, () => {
  for (const c of languageFixture.cases) {
    test(c.path || `(empty)`, () => expect(codeLanguageForPath(c.path)).toBe(c.expected))
  }
  test(`every mapped language is a codeLanguage`, () => {
    for (const c of languageFixture.cases) expect(CODE_LANGUAGE_NAMES).toContain(c.expected)
    expect([...CODE_LANGUAGE_NAMES]).toEqual([...coreCatalog.enums.codeLanguage])
  })
  test(`an explicit language wins over the title`, () => {
    expect(codeBlockLanguage(`rust`, `main.go`)).toBe(`rust`)
    expect(codeBlockLanguage(undefined, `main.go`)).toBe(`go`)
    expect(codeBlockLanguage(undefined, undefined)).toBe(`plain`)
  })
})

describe(`#EXP-2224 fixtures/search-match.json`, () => {
  for (const c of searchFixture.cases) {
    test(c.name, () => {
      const r = fuzzyRanges(c.text, c.query)
      expect(r === null ? null : r.map((x) => [x.start, x.end])).toEqual(c.ranges)
      expect(r === null ? null : r.map((x) => c.text.slice(x.start, x.end))).toEqual(c.marks)
    })
  }
})
