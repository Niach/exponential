import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/composer-context-row.json" with { type: "json" }
import { contextRow, type ContextRowInput } from "./composer-context-row"

describe(`composer-context-row.json`, () => {
  for (const c of fixture.cases) {
    test(c.name, () => {
      expect(contextRow(c.input as ContextRowInput)).toEqual(c.expected as ReturnType<typeof contextRow>)
    })
  }
  test(`every value is one the fixture names`, () => {
    for (const c of fixture.cases) {
      expect(fixture.values.start).toContain(c.expected.start)
      expect(fixture.values.device).toContain(c.expected.device)
      expect(fixture.values.account).toContain(c.expected.account)
    }
  })
})
