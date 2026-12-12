// @vitest-environment node
import { readFileSync } from "node:fs"
import { describe, expect, it } from "vitest"

// The seed writes the demo DB at import time, so it is read as source here.
const SEED = readFileSync(new URL(`./seed-screenshots.ts`, import.meta.url), `utf8`)

describe(`seed:screenshots sidebar_layout rows (#EXP-2715)`, () => {
  it(`only writes section 'team', the one sidebar_layout_section_check allows since migration 0346`, () => {
    const sections = [...SEED.matchAll(/section: `([a-z]+)`/g)].map((match) => match[1])
    expect(sections.length).toBeGreaterThan(0)
    expect(new Set(sections)).toEqual(new Set([`team`]))
  })
})

describe(`seed:screenshots agents rows (#EXP-2715)`, () => {
  // The legacy device_id/cli/account/model columns left the schema, and
  // drizzle drops unknown keys silently: a row seeded with them ran nowhere.
  it(`seeds every agent's runner on defaults, never on the legacy keys`, () => {
    const inserts = SEED.split(`insert(agents).values(`).slice(1).map((rest) => rest.slice(0, rest.indexOf(`await `)))
    expect(inserts.length).toBeGreaterThan(0)
    for (const insert of inserts) {
      expect(insert).toContain(`defaults: {`)
      expect(insert).not.toMatch(/^\s+(deviceId|cli|account|model):/m)
    }
  })
})
