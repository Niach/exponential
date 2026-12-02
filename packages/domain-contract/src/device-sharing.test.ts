import { describe, expect, it } from "bun:test"
import fixture from "../fixtures/device-sharing.json" with { type: "json" }
import prompts from "../fixtures/prompts.json" with { type: "json" }
import contract from "../contract.json" with { type: "json" }
import { shareConfirm, sharingSection, sharingTeamOrder } from "./device-sharing"

describe(`device-sharing.json (#EXP-2305)`, () => {
  it.each(fixture.sectionCases)(`section: $name`, (c) => {
    expect(sharingSection(c)).toBe(c.expect)
  })
  it.each(fixture.orderCases)(`order: $name`, (c) => {
    expect(sharingTeamOrder(c.teams).map((t) => t.id)).toEqual(c.expect)
  })
  it.each(fixture.confirmCases)(`confirm: $name`, (c) => {
    expect(shareConfirm(c)).toBe(c.expect)
  })
  it(`the unshare prompt exists`, () => {
    expect(prompts.prompts[`unshare-device`]).toBeDefined()
  })
  it(`every tool has its display row`, () => {
    const names = new Set(contract.expToolDisplay.tools.map((row: { name: string }) => row.name))
    for (const tool of fixture.tools) expect(names.has(tool), tool).toBe(true)
  })
})
