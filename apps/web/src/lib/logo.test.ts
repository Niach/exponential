// #EXP-3002: every logo file comes from `packages/icons/logo/exponential.svg`
// through `bun run logo`; a hand edit of one of them, or a new master without
// the run, fails here.
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { MARK, iconPath, parseMaster, textFiles } from "@exp/icons/logo"
import registry from "@exp/icons/icons.json" with { type: "json" }
import { FEEDBACK_STATES } from "@exp/domain-contract/feedback-mark"
import { describe, expect, it } from "vitest"

const repoRoot = join(import.meta.dirname, `..`, `..`, `..`, `..`)

describe(`the logo`, () => {
  for (const [path, contents] of Object.entries(textFiles())) {
    it(`${path} is the master's`, () => {
      expect(readFileSync(join(repoRoot, path), `utf8`)).toBe(contents)
    })
  }

  it(`the icon registry's glyph and the feedback mark's edges are the master's`, () => {
    expect(registry.custom[`brand-exponential`][0]![1]).toMatchObject({ d: iconPath() })
    expect(FEEDBACK_STATES.mark.blades.map(({ inner, outer }) => ({ inner, outer }))).toEqual(MARK.blades)
  })

  it(`refuses a master the feedback mark cannot sweep`, () => {
    expect(() => parseMaster(`<path d="M0 0 L1 1 Z"/>`)).toThrow(`a blade is`)
  })
})
