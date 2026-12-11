// @vitest-environment node
// #EXP-2707: every floor client tags its Check in with `preset`, so the
// server no longer tags an Assistant's untagged preset-cron schedule
// (`legacyCheckIn`); the Check in rule (`checkInProblem`) still holds.
import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))

const { checkedAgentTriggers } = await import(`@/lib/agents/assistant`)

describe(`checkedAgentTriggers`, () => {
  it(`stores an Assistant's untagged schedule on a preset cron as written`, () => {
    const triggers = [{ kind: `schedule` as const, cron: `0 9 * * *`, tz: `Europe/Vienna`, enabled: true }]
    const stored = checkedAgentTriggers(`assistant`, triggers)
    expect(stored).toEqual(triggers)
    expect((stored[0] as { preset?: string }).preset).toBeUndefined()
  })

  it(`still refuses two Check ins`, () => {
    expect(() =>
      checkedAgentTriggers(`assistant`, [
        { kind: `schedule` as const, cron: `*/15 * * * *`, preset: `15m` as const, enabled: true },
        { kind: `schedule` as const, cron: `0 * * * *`, preset: `1h` as const, enabled: true },
      ])
    ).toThrow(`Only one Check in per agent`)
  })
})
