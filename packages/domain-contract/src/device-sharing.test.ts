import { describe, expect, it } from "bun:test"
import fixture from "../fixtures/device-sharing.json" with { type: "json" }
import prompts from "../fixtures/prompts.json" with { type: "json" }
import contract from "../contract.json" with { type: "json" }
import {
  deviceTeamRows,
  deviceTeamsChange,
  deviceTeamsConfirm,
  deviceTeamsLabel,
  deviceTeamsNames,
  deviceTeamsSection,
  deviceTeamsSelect,
  devicePickup,
  runnerServes,
  type DeviceTeamsRowId,
} from "./device-sharing"

const teams = fixture.world.teams

describe(`device-sharing.json (#EXP-2305)`, () => {
  it.each(fixture.sectionCases)(`section: $name`, (c) => {
    expect(deviceTeamsSection(c)).toBe(c.expect as never)
  })
  it.each(fixture.rowCases)(`rows: $name`, (c) => {
    expect(deviceTeamRows(c.input)).toEqual(c.expect as never)
  })
  it.each(fixture.selectCases)(`select: $name`, (c) => {
    expect(deviceTeamsSelect({ ...c.input, row: c.input.row as DeviceTeamsRowId, teams })).toEqual(c.expect as never)
  })
  it.each(fixture.changeCases)(`change: $name`, (c) => {
    expect(deviceTeamsChange({ teams, value: c.input.value })).toEqual(c.expect)
  })
  it.each(fixture.labelCases)(`label: $name`, (c) => {
    expect(deviceTeamsLabel({ teams, teamIds: c.input.teamIds })).toBe(c.expect)
  })
  it.each(fixture.namesCases)(`names: $name`, (c) => {
    expect(deviceTeamsNames(c.names)).toBe(c.expect)
  })
  it.each(fixture.confirmCases)(`confirm: $name`, (c) => {
    expect(deviceTeamsConfirm({ ...c.input, row: c.input.row as DeviceTeamsRowId, teams })).toEqual(c.expect as never)
  })
  it.each(fixture.pickupCases)(`pickup: $name`, (c) => {
    expect(devicePickup(c.input)).toEqual(c.expect)
  })
  it.each(fixture.dispatchCases)(`dispatch: $name`, (c) => {
    expect(runnerServes(c.input)).toBe(c.expect)
  })
  it(`the unshare prompt exists`, () => {
    expect((prompts.prompts as Record<string, unknown>)[`unshare-device`]).toBeDefined()
  })
  it(`every tool has its display row`, () => {
    const names = new Set(contract.expToolDisplay.tools.map((row: { name: string }) => row.name))
    for (const tool of fixture.tools) expect(names.has(tool), tool).toBe(true)
  })
})
