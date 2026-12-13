import { describe, expect, it } from "vitest"

import { agentEffortValues, agentModelValues, defaultModelFor } from "@/lib/coding-launch-prefs"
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
