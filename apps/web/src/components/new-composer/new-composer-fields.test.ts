import { describe, expect, it } from "vitest"
import { CLI_DEFAULT_EFFORT } from "@/components/launch-dialog/launch-options-pane"
import { modelEffortLabel, modelEffortOptions } from "@/components/new-composer/new-composer-fields"

// new-composer.json `bottomRow.device`: a device's model + effort is ONE
// Select (iOS `modelEffortSelect`), the trigger always names the model.
describe(`model + effort`, () => {
  it(`labels the CLI default effort as the model alone`, () => {
    expect(modelEffortLabel(`opus`, CLI_DEFAULT_EFFORT)).toBe(`Opus`)
    expect(modelEffortLabel(`opus`, `high`)).toBe(`Opus · High`)
  })

  it(`lists every model with every effort, the default first`, () => {
    const options = modelEffortOptions(`claude`)
    expect(options[0]?.value.endsWith(`|${CLI_DEFAULT_EFFORT}`)).toBe(true)
    expect(options.every((option) => option.value.includes(`|`))).toBe(true)
    expect(options.some((option) => option.label.includes(` · `))).toBe(true)
    expect(options.some((option) => /default/i.test(option.label))).toBe(false)
  })
})
