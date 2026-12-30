import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/appearance.json" with { type: "json" }
import { appearanceMode, inkOnLight, parseAppearance } from "./appearance"

describe(`appearance`, () => {
  for (const c of fixture.modeCases) {
    test(`${c.stored ?? `nothing stored`}, system ${c.systemDark ? `dark` : `light`}`, () => {
      const choice = parseAppearance(c.stored)
      expect(choice as string).toBe(c.choice)
      expect(appearanceMode(choice, c.systemDark) as string).toBe(c.mode)
    })
  }

  for (const c of fixture.inkCases) {
    test(`ink ${c.hex}`, () => expect(inkOnLight(c.hex)).toBe(c.light))
  }
})
