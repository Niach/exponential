import { describe, expect, it } from "vitest"
import { CLI_DEFAULT_EFFORT } from "@/components/launch-dialog/launch-options-pane"
import { deviceTabFields, modelEffortLabel, modelEffortOptions } from "@/components/new-composer/new-composer-fields"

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

// #EXP-2746 (phone-runner.json): a phone's device tab runs its local agent.
describe(`a phone's device tab`, () => {
  const fields = [{ id: `repository` }, { id: `model` }, { id: `account` }]

  it(`keeps every field for a desktop or server agent`, () => {
    expect(deviceTabFields(fields, `claude`).map((field) => field.id)).toEqual([`repository`, `model`, `account`])
    expect(deviceTabFields(fields, `codex`).map((field) => field.id)).toEqual([`repository`, `model`, `account`])
  })

  it(`shows the model alone for the local agent (no repository, no account)`, () => {
    expect(deviceTabFields(fields, `local`).map((field) => field.id)).toEqual([`model`])
  })

  it(`lists the local models, one row each, the ones the phone lacks disabled`, () => {
    const phone = { models: { items: [{ id: `llm.qwen3.5-0.8b`, state: `installed`, active: true }] } }
    const options = modelEffortOptions(`local`, phone)
    expect(options.map((option) => [option.value, option.disabled ?? false])).toEqual([
      [`qwen3.5-2b|${CLI_DEFAULT_EFFORT}`, true],
      [`qwen3.5-0.8b|${CLI_DEFAULT_EFFORT}`, false],
    ])
    expect(options.some((option) => option.label.includes(` · `))).toBe(false)
  })

  it(`never disables a coding agent's models`, () => {
    expect(modelEffortOptions(`claude`, { models: null }).some((option) => option.disabled)).toBe(false)
  })
})
