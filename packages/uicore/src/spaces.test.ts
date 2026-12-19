import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/spaces.json" with { type: "json" }
import { cuTray, spaceFull, spaceGrid, spaceRows, spaceTiles, spaceWindow, type SpaceBox, type SpaceDisplay, type TrayInput, type SpaceInput, type SpaceSession } from "./spaces"

describe(`spaces.json rows (#EXP-2024)`, () => {
  test(`has its cases`, () => expect(fixture.rows.length).toBeGreaterThanOrEqual(8))
  for (const c of fixture.rows) test(c.name, () => expect(spaceRows(c.spaces as SpaceInput[], c.sessions as SpaceSession[])).toEqual(c.expected as ReturnType<typeof spaceRows>))
})

describe(`spaces.json window (#EDE-369)`, () => {
  test(`has its cases`, () => expect(fixture.window.length).toBeGreaterThanOrEqual(2))
  for (const c of fixture.window) test(c.name, () => expect(spaceWindow(c.display as SpaceDisplay)).toEqual(c.expected))
})

describe(`spaces.json grid (#EDE-369)`, () => {
  test(`has its cases`, () => expect(fixture.grid.length).toBeGreaterThanOrEqual(12))
  for (const c of fixture.grid) test(c.name, () => expect(spaceGrid(c.count, c.box as SpaceBox)).toEqual(c.expected as ReturnType<typeof spaceGrid>))
})

describe(`spaces.json tiles (#EDE-369)`, () => {
  test(`has its cases`, () => expect(fixture.tiles.length).toBeGreaterThanOrEqual(2))
  for (const c of fixture.tiles) test(c.name, () => expect(spaceTiles(c.input as TrayInput)).toEqual(c.expected as ReturnType<typeof spaceTiles>))
})

describe(`spaces.json full (#EDE-369)`, () => {
  test(`has its cases`, () => expect(fixture.full.length).toBeGreaterThanOrEqual(6))
  for (const c of fixture.full) test(c.name, () => expect(spaceFull(c.ids, c.current, c.box as SpaceBox)).toEqual(c.expected as ReturnType<typeof spaceFull>))
})

describe(`spaces.json tray (#EDE-266)`, () => {
  test(`has its cases`, () => expect(fixture.tray.length).toBeGreaterThanOrEqual(10))
  for (const c of fixture.tray) test(c.name, () => expect(cuTray(c.input as TrayInput)).toEqual(c.expected as ReturnType<typeof cuTray>))
})
