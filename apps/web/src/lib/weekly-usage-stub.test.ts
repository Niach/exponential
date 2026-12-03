import { describe, expect, it } from "vitest"
import { weeklyUsageView } from "@exp/domain-contract/weekly-usage"
import { weeklyUsageStub } from "@/lib/weekly-usage-stub"

describe(`weeklyUsageStub`, () => {
  it(`is off unless a known preset is named`, () => {
    const now = new Date(`2026-12-03T19:00:00Z`)
    expect(weeklyUsageStub(undefined, now)).toBeNull()
    expect(weeklyUsageStub(``, now)).toBeNull()
    expect(weeklyUsageStub(`nope`, now)).toBeNull()
    expect(weeklyUsageStub(`__proto__`, now)).toBeNull()
  })

  it(`stamps the preset into the current window, any week`, () => {
    const now = new Date(`2027-02-17T12:00:00Z`)
    const feed = weeklyUsageStub(`s-blocked`, now)
    expect(feed?.usage?.windowStart).toBe(`2027-02-15T08:00:00.000Z`)
    const view = weeklyUsageView({ now: now.toISOString(), utcOffsetMinutes: 60, feed })
    expect(view?.blocked).toBe(true)
    expect(view?.alert?.actions.map((action) => action.id)).toEqual([`upgrade`, `ownAccount`])
  })
})
