import { describe, expect, it } from "vitest"

import { agentEffortValues, agentModelValues, defaultModelFor, foldRetiredModel } from "@/lib/coding-launch-prefs"
import { effortLabel, modelLabel } from "@/components/launch-dialog/launch-options-pane"

// Session ceece8e3 (owner 2026-12-12): GPT-6.3 Astra is codex's default for
// every user who never picked a model; the older models stay pickable.
describe(`codex models`, () => {
  it(`defaults codex to gpt-6.3-astra and claude to opus`, () => {
    expect(defaultModelFor(`codex`)).toBe(`gpt-6.3-astra`)
    expect(defaultModelFor(`claude`)).toBe(`opus`)
  })

  it(`lists gpt-6.3-astra first and keeps the older models, with no blank row`, () => {
    const models = agentModelValues(`codex`)
    expect(models[0]).toBe(`gpt-6.3-astra`)
    for (const older of [`gpt-6.2-sol`, `gpt-6-astra`, `gpt-6-luna`, `gpt-5.6-terra`, `gpt-5.6-luna`]) {
      expect(models).toContain(older)
    }
    expect(models).not.toContain(``)
  })

  it(`labels every codex model explicitly`, () => {
    expect(modelLabel(`gpt-6.3-astra`)).toBe(`GPT-6.3 Astra`)
    for (const value of agentModelValues(`codex`)) {
      expect(modelLabel(value)).toMatch(/^GPT-\d/)
    }
  })

  it(`offers codex's ultra effort`, () => {
    expect(agentEffortValues(`codex`)).toContain(`ultra`)
    expect(effortLabel(`ultra`)).toBe(`Ultra`)
  })
})

// Owner 2026-12-21: Opus 5.6 is the default; Opus 5.5 and Sonnet are gone.
describe(`claude models (Opus 5.6)`, () => {
  it(`lists Fable, Opus and Haiku, no Sonnet, and defaults to opus`, () => {
    expect(agentModelValues(`claude`)).toEqual([`fable`, `opus`, `haiku`])
    expect(defaultModelFor(`claude`)).toBe(`opus`)
  })

  it(`a retired sonnet folds onto opus; everything else passes through`, () => {
    expect(foldRetiredModel(`sonnet`)).toBe(`opus`)
    expect(foldRetiredModel(` sonnet `)).toBe(`opus`)
    for (const kept of [`opus`, `fable`, `haiku`, `gpt-6.3-astra`, `local:r9-4b`, `off`, ``]) {
      expect(foldRetiredModel(kept)).toBe(kept)
    }
    expect(foldRetiredModel(null)).toBeNull()
    expect(foldRetiredModel(undefined)).toBeUndefined()
    expect(foldRetiredModel(`toString`)).toBe(`toString`)
  })
})
