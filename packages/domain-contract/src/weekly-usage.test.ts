import { describe, expect, it } from "bun:test"
import fixture from "../fixtures/weekly-usage.json" with { type: "json" }
import { weeklyUsageView, type WeeklyUsageInput } from "./weekly-usage"

// #EXP-2370: weekly-usage.json, replayed ×4 (desktop `domain::weekly_usage`,
// iOS `WeeklyUsageTests`, Android `WeeklyUsageTest`) with the same names.
describe(`weekly-usage.json`, () => {
  for (const c of fixture.cases) {
    it(c.name, () => {
      expect(weeklyUsageView(c.input as WeeklyUsageInput)).toEqual(c.expected as never)
    })
  }

  it(`covers the rules a port has to get right`, () => {
    const names = fixture.cases.map((c) => c.name)
    expect(new Set(names).size).toBe(names.length)
    const views = fixture.cases.map((c) => c.expected)
    expect(views.some((view) => view === null)).toBe(true)
    for (const level of [`normal`, `warning`, `danger`]) {
      expect(views.some((view) => view?.severity === level), level).toBe(true)
    }
    // Blocked with and without the Alert, S and M actions.
    expect(views.some((view) => view?.blocked && view.alert === null)).toBe(true)
    expect(views.some((view) => view?.alert?.actions.length === 2)).toBe(true)
    expect(views.some((view) => view?.alert?.actions.length === 1 && view.alert.detail !== null)).toBe(true)
    // Every share list sums to 100.
    for (const view of views) {
      if (!view || view.rows.length === 0) continue
      expect(view.rows.reduce((sum, row) => sum + Number.parseInt(row.share, 10), 0)).toBe(100)
      expect(view.bar.reduce((sum, slice) => sum + slice.percent, 0)).toBeLessThanOrEqual(100)
    }
  })

  it(`every stub preset draws`, () => {
    for (const [name, feed] of Object.entries(fixture.stubs)) {
      const view = weeklyUsageView({ now: `2026-12-03T19:00:00Z`, utcOffsetMinutes: 0, feed })
      expect(view, name).not.toBeNull()
    }
  })
})
