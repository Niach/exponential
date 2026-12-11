// @vitest-environment node
// #EXP-1439 (agent-settings.json `assistant.prompt`): the Assistant's prompt
// is built in and versioned.
import { describe, expect, it } from "vitest"
import { ASSISTANT, ASSISTANT_COPY } from "@exp/domain-contract/agent-settings"

describe(`the Assistant's built-in prompt`, () => {
  it(`is versioned text and the page has no instructions section`, () => {
    expect(ASSISTANT.prompt.version).toBeGreaterThanOrEqual(2)
    expect(ASSISTANT.prompt.text).toContain(`status card`)
    expect(ASSISTANT.sections).not.toContain(`instructions`)
  })

  // #EXP-2709: the one-time migration's header copy is no client's.
  it(`the copy no longer carries the migration's header`, () => {
    expect(ASSISTANT_COPY).not.toHaveProperty(`legacyInstructions`)
  })
})
