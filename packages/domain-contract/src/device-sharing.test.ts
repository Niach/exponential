import { describe, expect, it } from "bun:test"
import fixture from "../fixtures/device-sharing.json" with { type: "json" }
import prompts from "../fixtures/prompts.json" with { type: "json" }
import contract from "../contract.json" with { type: "json" }
import { deviceTeamOrder, deviceTeamRows, deviceTeamsConfirm, deviceTeamsSection, devicePickup, runnerServes } from "./device-sharing"

const teams = fixture.world.teams

describe(`device-sharing.json (#EXP-2305)`, () => {
  it.each(fixture.sectionCases)(`section: $name`, (c) => {
    expect(deviceTeamsSection(c)).toBe(c.expect as never)
  })
  it.each(fixture.orderCases)(`order: $name`, (c) => {
    expect(deviceTeamOrder(c.teams).map((t) => t.id)).toEqual(c.expect)
  })
  it.each(fixture.rowCases)(`rows: $name`, (c) => {
    expect(deviceTeamRows(c.input)).toEqual(c.expect as never)
  })
  it.each(fixture.confirmCases)(`confirm: $name`, (c) => {
    expect(deviceTeamsConfirm({ ...c.input, teams } as never)).toEqual(c.expect as never)
  })
  it.each(fixture.pickupCases)(`pickup: $name`, (c) => {
    expect(devicePickup(c.input)).toEqual(c.expect)
  })
  it.each(fixture.dispatchCases)(`dispatch: $name`, (c) => {
    expect(runnerServes(c.input)).toBe(c.expect)
  })
  it(`the unshare prompt exists`, () => {
    expect(prompts.prompts[`unshare-device`]).toBeDefined()
  })
  it(`every tool has its display row`, () => {
    const names = new Set(contract.expToolDisplay.tools.map((row: { name: string }) => row.name))
    for (const tool of fixture.tools) expect(names.has(tool), tool).toBe(true)
  })
})
