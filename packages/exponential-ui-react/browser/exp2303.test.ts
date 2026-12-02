// #EXP-2303 (fixtures/touch-targets.json): on a PHONE surface every control
// keeps its painted box and answers taps on an invisible hit area grown to
// `touchTarget` (44) on each short axis; a direct hit on a neighbour wins;
// a wide surface grows nothing. Measured in Chromium with elementFromPoint.
// EXP2303_SHOT=<path> saves the phone page with the hit areas outlined.

import { afterAll, beforeAll, expect, it } from "vitest"
import type { Page } from "playwright"
import fixture from "../../exponential-ui/fixtures/touch-targets.json" with { type: "json" }
import { openPage, startHarness, type Harness } from "./support"

let h: Harness
beforeAll(async () => {
  h = await startHarness()
})
afterAll(async () => h?.close())

const node = {
  id: `root`,
  component: `Stack`,
  props: { gap: `lg` },
  style: { padding: 24 },
  children: [
    { id: `go`, component: `Button`, props: { label: `Go` } },
    { id: `more`, component: `Button`, props: { icon: `ui-more`, size: `icon-xs`, variant: `ghost`, accessibility: { label: `More` } } },
    { id: `agree`, component: `Checkbox`, props: { label: `Agree`, name: `agree` } },
    { id: `wifi`, component: `Switch`, props: { label: `Wi-Fi`, name: `wifi` } },
    { id: `tag`, component: `Chip`, props: { label: `Design`, pressable: true } },
    { id: `name`, component: `Input`, props: { label: `Name`, name: `name` } },
    {
      id: `rows`,
      component: `List`,
      children: [
        { id: `r1`, component: `Row`, props: { title: `First`, pressable: true } },
        { id: `r2`, component: `Row`, props: { title: `Second`, pressable: true } },
      ],
    },
  ],
}

/** Per control id: the painted box and which control a tap just outside its
 *  top edge and left edge lands on. */
async function probe(page: Page, ids: string[]) {
  return page.evaluate((ids) => {
    const owner = (el: Element | null) => el?.closest(`[data-xui-id]`)?.getAttribute(`data-xui-id`) ?? null
    const out: Record<string, { width: number; height: number; above: string | null; before: string | null; tag: string }> = {}
    for (const id of ids) {
      const host = document.querySelector(`[data-xui-id="${id}"]`)!
      const target = host.matches(`button,[role]`) ? host : (host.querySelector(`button,[role=checkbox],[role=switch],input`) ?? host)
      const r = target.getBoundingClientRect()
      const cx = r.left + r.width / 2
      const cy = r.top + r.height / 2
      const hitOf = (x: number, y: number) => {
        const el = document.elementFromPoint(x, y)
        if (el && (el === target || target.contains(el))) return id
        return el && host.contains(el) ? `${id} (label)` : owner(el)
      }
      out[id] = { width: r.width, height: r.height, above: hitOf(cx, r.top - 2), before: hitOf(r.left - 2, cy), tag: target.tagName.toLowerCase() }
    }
    return out
  }, ids)
}

const IDS = [`go`, `more`, `agree`, `wifi`, `tag`, `name`, `r1`, `r2`]

it(`a phone surface grows invisible hit areas, a neighbour's own box wins`, async () => {
  const page = await openPage(h, { view: `tree`, tree: JSON.stringify(node), data: `{}`, theme: `exponential`, mode: `dark`, width: 390 }, { width: 390, height: 800 })
  await page.waitForSelector(`.xui-surface[data-xui-touch] [data-xui-id="r2"]`)
  const got = await probe(page, IDS)
  if (process.env.EXP2303_SHOT) {
    await page.addStyleTag({ content: `.xui-surface[data-xui-touch] *::after{outline:1px dashed #f43f5e;outline-offset:-1px}` })
    await page.screenshot({ path: process.env.EXP2303_SHOT })
  }
  for (const id of [`go`, `more`, `agree`, `wifi`, `tag`]) {
    expect(got[id]!.height, `${id} keeps its painted height`).toBeLessThan(fixture.target)
    expect(got[id]!.above, `${id} answers a tap just above it`).toBe(id)
  }
  expect(got.more!.before, `a narrow icon button answers beside it too`).toBe(`more`)
  expect(got.name!.above, `a text field is its own target`).not.toBe(`name`)
  expect(got.r2!.above, `a tap at the bottom of the row above stays on it`).toBe(`r1`)
  await page.context().close()
})

it(`a wide surface grows nothing`, async () => {
  const page = await openPage(h, { view: `tree`, tree: JSON.stringify(node), data: `{}`, theme: `exponential`, mode: `dark`, width: 1024 }, { width: 1024, height: 800 })
  await page.waitForSelector(`[data-xui-id="r2"]`)
  expect(await page.$(`.xui-surface[data-xui-touch]`)).toBeNull()
  const got = await probe(page, IDS)
  for (const id of [`go`, `more`, `agree`, `wifi`, `tag`]) expect(got[id]!.above, id).not.toBe(id)
  await page.context().close()
})
