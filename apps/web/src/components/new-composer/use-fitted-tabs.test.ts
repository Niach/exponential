import { describe, expect, it } from "vitest"
import { composerTabs } from "@exp/domain-contract/new-composer"
import { measureTabs, steadyRoom, tabsFit } from "@/components/new-composer/use-fitted-tabs"

// new-composer.json #EXP-2974: `fits`, the measured input of `composerRow`.
const agents = [`Assistant`, `CRM`, `Invoices`].map((name, index) => ({
  id: `a${index}`,
  name,
  role: index === 0 ? `assistant` : null,
  sortOrder: index,
  ownerId: `u1`,
}))
const { tabs } = composerTabs({
  agents,
  me: `u1`,
  devices: [{ id: `d1`, name: `mint`, online: true, coding: true }],
  picked: null,
})
const width = () => 100
const metrics = { inset: 6, gap: 4, divider: 25 }

describe(`tabsFit`, () => {
  it(`fits while the width is unknown`, () => {
    expect(tabsFit(tabs, null, width)).toBe(true)
    expect(tabsFit(tabs, 0, width)).toBe(true)
  })

  it(`counts every tab, the gaps, the inset and the divider`, () => {
    const exact = 6 + 5 * 100 + 3 * 4 + 25
    expect(tabsFit(tabs, exact, width, metrics)).toBe(true)
    expect(tabsFit(tabs, exact - 1, width, metrics)).toBe(false)
  })
})

describe(`steadyRoom`, () => {
  it(`the team filter coming with a tab never flips the row; a resize measures afresh`, () => {
    let room = steadyRoom(null, 800, 780)
    room = steadyRoom(room, 800, 690)
    expect(room.room).toBe(690)
    // Back on an agent tab the filter goes: the room stays.
    room = steadyRoom(room, 800, 780)
    expect(room.room).toBe(690)
    expect(steadyRoom(room, 900, 880)).toEqual({ outer: 900, room: 880 })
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
