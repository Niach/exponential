import { describe, expect, it } from "vitest"
import { composerTabs } from "@exp/domain-contract/new-composer"
import { fitTabs, measureTabs } from "@/components/new-composer/use-fitted-tabs"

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

  it(`no row is ever wider than its room, whatever the width, the names and the pick (#EXP-2855)`, () => {
    const german = [`Assistent`, `Rechnungsprüfung`, `Urlaubsplanung und Vertretung`, `Barrierefreiheitsprüfung`, `Kundenzufriedenheitsumfragen`].map(
      (name, index) => ({ id: `g${index}`, name, role: index === 0 ? `assistant` : null, sortOrder: index, ownerId: `u1` })
    )
    const metrics = { inset: 6, gap: 4, divider: 25 }
    const widthOf = (tab: { label: string }) => 40 + tab.label.length * 8
    for (const roster of [agents, german]) {
      for (const picked of [null, `issue`, `agent:${roster.at(-1)!.id}`, `device:d1`]) {
        const row = composerTabs({
          agents: roster,
          me: `u1`,
          devices: [{ id: `d1`, name: `Büro-Rechner`, online: true, coding: true }],
          picked,
          formFactor: `wide`,
        })
        for (let room = 120; room <= 1200; room += 7) {
          const { shown, hidden } = fitTabs(row.visible, row.selected, room, widthOf, metrics)
          const used = shown.reduce(
            (sum, tab, index) => sum + widthOf(tab) + (index === 0 ? 0 : tab.separatorBefore ? metrics.divider : metrics.gap),
            metrics.inset
          )
          if (shown.length > 1) expect(used).toBeLessThanOrEqual(room)
          expect(shown.some((tab) => tab.value === row.selected)).toBe(true)
          expect(shown.length + hidden.length).toBe(row.visible.length)
        }
      }
    }
  })

  it(`a selected tab too long to share the row stands alone`, () => {
    const row = tabs(`agent:a5`)
    const fitted = fitTabs(row.visible, row.selected, 150, width)
    expect(fitted.shown.map((tab) => tab.label)).toEqual([`Team dashboard`])
    expect(fitted.hidden[0]!.label).toBe(`Issue`)
  })
})

describe(`measureTabs`, () => {
  // 0.95 = the dialog's opening zoom: rects are scaled, the layout is not.
  it.each([1, 0.95])(`reads the painted tabs by label, with the gap, the divider and the inset (zoom %s)`, (zoom) => {
    const box = document.createElement(`div`)
    box.innerHTML =
      `<div class="xui-Tabs-list"><button class="xui-Tabs-tab">Issue</button><button class="xui-Tabs-tab">CRM</button><hr/><button class="xui-Tabs-tab">mint</button></div>`
    const at = (el: Element, left: number, size: number) => {
      el.getBoundingClientRect = () => new DOMRect(left * zoom, 0, size * zoom, 30)
    }
    Object.defineProperty(box, `offsetWidth`, { value: 700 })
    at(box, 0, 700)
    at(box.firstElementChild!, 10, 400)
    const [issue, crm, mint] = [...box.querySelectorAll(`button`)]
    at(issue!, 13, 70)
    at(crm!, 87, 60)
    at(mint!, 172, 80)
    const { widths, metrics } = measureTabs(box)
    expect([...widths.keys()]).toEqual([`Issue`, `CRM`, `mint`])
    for (const [label, size] of [[`Issue`, 70], [`CRM`, 60], [`mint`, 80]] as const) expect(widths.get(label)).toBeCloseTo(size)
    expect(metrics.inset).toBeCloseTo(6)
    expect(metrics.gap).toBeCloseTo(4)
    expect(metrics.divider).toBeCloseTo(25)
  })
})
