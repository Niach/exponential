import { describe, expect, it } from "vitest"
import { composerTabs } from "@exp/domain-contract/new-composer"
import { fitTabs } from "@/components/new-composer/use-fitted-tabs"

// #EXP-2696: the top row never clips a tab: what does not fit its width
// joins `···`, the selected tab always shown (in the last place).
const agents = [`Assistant`, `CRM`, `Invoices`, `Leave planner`, `Release checklist`, `Team dashboard`].map((name, index) => ({
  id: `a${index}`,
  name,
  role: index === 0 ? `assistant` : null,
  sortOrder: index,
  ownerId: `u1`,
}))
const tabs = (picked: string | null) =>
  composerTabs({ agents, me: `u1`, devices: [], picked, formFactor: `wide` })
const width = () => 100

describe(`fitTabs`, () => {
  it(`keeps every tab while the width is unknown`, () => {
    const row = tabs(null)
    expect(fitTabs(row.visible, row.selected, null, width).shown).toHaveLength(row.visible.length)
  })

  it(`keeps what fits, hands the rest to ···`, () => {
    const row = tabs(null)
    const fitted = fitTabs(row.visible, row.selected, 8 + 3 * 100 + 50, width)
    expect(fitted.shown.map((tab) => tab.label)).toEqual([`Issue`, `Assistant`, `CRM`])
    expect(fitted.hidden.map((tab) => tab.label)).toEqual([`Invoices`, `Leave planner`, `Release checklist`, `Team dashboard`])
  })

  it(`the selected tab is never hidden: it takes the last place`, () => {
    const row = tabs(`agent:a5`)
    const fitted = fitTabs(row.visible, row.selected, 8 + 3 * 100 + 50, width)
    expect(fitted.shown.map((tab) => tab.label)).toEqual([`Issue`, `Assistant`, `Team dashboard`])
    expect(fitted.hidden.map((tab) => tab.label)).toContain(`CRM`)
  })

  it(`a picked device behind the divider counts the divider`, () => {
    const row = composerTabs({
      agents,
      me: `u1`,
      devices: [{ id: `d1`, name: `Alex's MacBook Pro`, online: true, coding: true }],
      picked: `device:d1`,
      formFactor: `wide`,
    })
    // Issue + Assistant + CRM + the device fit without the divider, not with it.
    const fitted = fitTabs(row.visible, row.selected, 8 + 4 * 100 + 10, width)
    expect(fitted.shown.map((tab) => tab.label)).toEqual([`Issue`, `Assistant`, `Alex's MacBook Pro`])
    expect(fitted.shown.at(-1)!.separatorBefore).toBe(true)
  })
})
