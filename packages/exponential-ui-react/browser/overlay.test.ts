// VAPP-87 acceptance: the overlay fixture — a Popover on a Radix portal lands
// where the core's placement rule (`placeOverlay`) says, same side and flip
// result, position within tolerance.

import { afterAll, beforeAll, describe, expect, it } from "vitest"
import { placeInsetOverlay, placeOverlay } from "@exponential_app/eui"
import overlays from "@exponential_app/eui/fixtures/overlay-geometry.json"
import { openPage, startHarness, type Harness } from "./support"

type Case = { name: string; anchor: { x: number; y: number; width: number; height: number }; size: { width: number; height: number }; viewport: { width: number; height: number }; side: `top` | `right` | `bottom` | `left`; align?: `start` | `center` | `end`; matchAnchorWidth?: boolean; expected: { x: number; y: number; side: string; flipped: boolean } }
const cases = overlays.cases as Case[]
const tolerance = overlays.tolerancePx as number

let h: Harness
beforeAll(async () => {
  h = await startHarness()
})
afterAll(async () => h?.close())

describe(`overlay-geometry.json in Chromium`, () => {
  cases.forEach((c, i) => {
    it(`${c.name}: side ${c.expected.side}${c.expected.flipped ? ` (flipped)` : ``}`, async () => {
      const page = await openPage(h, { view: `overlay`, case: i }, { width: c.viewport.width, height: c.viewport.height })
      await page.waitForSelector(`[data-xui-overlay="Popover"]`)
      await page.waitForTimeout(150)
      const got = (await page.evaluate(() => window.__xuiOverlay!())) as { x: number; y: number; w: number; h: number; side: string }
      await page.context().close()
      expect(got).not.toBeNull()
      // The content's own box (the child + the recipe's padding) is what
      // Radix placed; the rule is replayed with that measured size.
      const want = placeOverlay(c.anchor, { width: got.w, height: got.h }, c.viewport, { side: c.side, align: c.align })
      expect(got.side).toBe(c.expected.side)
      expect(want.side).toBe(c.expected.side)
      expect(Math.abs(got.x - want.x), `x: radix ${got.x} rule ${want.x}`).toBeLessThanOrEqual(tolerance)
      expect(Math.abs(got.y - want.y), `y: radix ${got.y} rule ${want.y}`).toBeLessThanOrEqual(tolerance)
      // `matchAnchorWidth`: the panel is exactly the anchor's width.
      if (c.matchAnchorWidth) expect(Math.abs(got.w - c.anchor.width), `width: ${got.w} anchor ${c.anchor.width}`).toBeLessThanOrEqual(tolerance)
    })
  })
})

// #EXP-1629: the `inset` cases, a pill Select (the plain and the searchable
// popup) EXACTLY where `placeInsetOverlay` puts it, with the measured pill
// and popup: the inset, the clamp, then whole px from the pill (no
// tolerance; half a px is a device px at 2x).
type InsetCase = { name: string; anchor: { x: number; y: number }; viewport: { width: number; height: number }; side: `bottom`; align: `start` | `end`; offset: number; padding: number; inset: number; expected: { side: string } }
describe(`overlay-geometry.json inset (a pill Select) in Chromium`, () => {
  ;(overlays.inset as InsetCase[]).forEach((c, i) => {
    for (const searchable of [false, true]) {
      it(`${c.name}${searchable ? ` (searchable)` : ``}`, async () => {
        const page = await openPage(h, { view: `inset`, case: i, searchable: searchable ? 1 : 0 }, c.viewport)
        await page.click(`[role="combobox"]`)
        await page.waitForSelector(`[data-xui-overlay="Select"]`)
        // The popup's open animation (a scale) settles before it is measured.
        await page.evaluate(() => Promise.all(document.querySelector(`[data-xui-overlay="Select"]`)!.getAnimations({ subtree: true }).map((a) => a.finished)))
        await page.waitForTimeout(150)
        const got = (await page.evaluate(() => (window as unknown as { __xuiOverlay: () => unknown }).__xuiOverlay())) as { x: number; y: number; w: number; h: number; side: string; anchor: { x: number; y: number; width: number; height: number } }
        await page.context().close()
        expect(got).not.toBeNull()
        expect(got.anchor.x).toBe(c.anchor.x)
        expect(got.anchor.y).toBe(c.anchor.y)
        const want = placeInsetOverlay(got.anchor, { width: got.w, height: got.h }, c.viewport, { side: c.side, align: c.align, offset: c.offset, padding: c.padding }, c.inset)
        expect(want.side).toBe(c.expected.side)
        expect(got.side).toBe(c.expected.side)
        expect(got.x, `x`).toBeCloseTo(want.x, 3)
        expect(got.y, `y`).toBeCloseTo(want.y, 3)
      })
    }
  })
})

// #EXP-2460 (`sheet`): an open press Menu on a phone (a touch viewport below
// `md`) is the bottom sheet: the viewport's full width at x 0, its bottom
// edge on the viewport's, the Drawer handle first, the scrim behind; a wide
// mouse viewport keeps the anchored popup.
type SheetCase = { name: string; viewport: { width: number; height: number } }
describe(`overlay-geometry.json sheet in Chromium`, () => {
  for (const c of overlays.sheet.geometry as SheetCase[]) {
    it(c.name, async () => {
      const page = await openPage(h, { view: `sheet` }, c.viewport, { context: { hasTouch: true, isMobile: true } })
      await page.waitForSelector(`[data-xui-overlay="Menu"][data-xui-sheet]`)
      await page.evaluate(() => Promise.all(document.querySelector(`[data-xui-overlay="Menu"]`)!.getAnimations({ subtree: true }).map((a) => a.finished)))
      const got = await page.evaluate(() => {
        const el = document.querySelector<HTMLElement>(`[data-xui-overlay="Menu"]`)!
        const r = el.getBoundingClientRect()
        return { x: r.left, bottom: r.bottom, w: r.width, first: el.firstElementChild?.getAttribute(`data-xui-part`), scrim: document.querySelector(`[data-xui-overlay-backdrop="Menu"]`)?.getAttribute(`data-xui-part`), rows: el.querySelectorAll(`.xui-Menu-item`).length }
      })
      await page.context().close()
      expect(got.x).toBe(0)
      expect(got.w).toBe(c.viewport.width)
      expect(Math.abs(got.bottom - c.viewport.height)).toBeLessThanOrEqual(1)
      expect(got.first).toBe(`Drawer/handle`)
      expect(got.scrim).toBe(`Drawer/overlay`)
      expect(got.rows).toBe(2)
    })
  }
  it(`a wide mouse viewport keeps the popup`, async () => {
    const page = await openPage(h, { view: `sheet` }, { width: 1024, height: 768 })
    await page.waitForSelector(`[data-xui-overlay="Menu"]`)
    const sheet = await page.evaluate(() => document.querySelector(`[data-xui-overlay="Menu"]`)!.hasAttribute(`data-xui-sheet`))
    await page.context().close()
    expect(sheet).toBe(false)
  })
})
