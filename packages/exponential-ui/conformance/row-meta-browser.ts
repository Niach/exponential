// #EXP-2202: fixtures/row-meta.json through a web renderer in headless
// Chromium: each case mounts in the harness's `?view=mount` (exponential
// theme) at its `width` and again at the fixture's `wide`; every `natural`
// id keeps the same width at both (±0.5 px) and, at `width`, ends inside the
// `row` id's box. `__xuiMount` paints light (it takes no mode): the mode
// changes colours, never a width.

import type { Browser } from "playwright"
import fixture from "../fixtures/row-meta.json" with { type: "json" }
import { bunHarness, launchChromium, pageUrl } from "./browser-page"

interface Case {
  name: string
  width: number
  tree: unknown
  row: string
  natural: string[]
  /** #EXP-2622: pairs of ids that end at the same inline position at `width`. */
  sameEnd?: [string, string][]
}

type Box = { left: number; right: number; width: number } | null

/** Every case's mismatches (`<case>: <id> …`), empty when all pass. */
export async function replayRowMeta(serveScript: string): Promise<{ ran: number; failures: string[] }> {
  const { wide, cases } = fixture as unknown as { wide: number; cases: Case[] }
  const served = await bunHarness(serveScript).start()
  const browser: Browser = await launchChromium()
  const failures: string[] = []
  let ran = 0
  try {
    const page = await (await browser.newContext({ viewport: { width: wide + 80, height: 900 }, deviceScaleFactor: 1 })).newPage()
    await page.goto(pageUrl(served.baseUrl, { view: `mount` }))
    await page.waitForFunction(() => typeof (window as unknown as { __xuiMount?: unknown }).__xuiMount === `function`)
    const boxes = async (tree: unknown, width: number, ids: string[]) => {
      await page.evaluate(([t, o]) => (window as unknown as { __xuiMount: (t: unknown, o: unknown) => Promise<void> }).__xuiMount(t, o), [tree, { width, theme: `exponential` }] as const)
      return page.evaluate((ids) => {
        const out: Record<string, { left: number; right: number; width: number } | null> = {}
        for (const id of ids) {
          const el = document.querySelector(`[data-xui-id="${id}"]`)
          if (!el) { out[id] = null; continue }
          const r = el.getBoundingClientRect()
          out[id] = { left: r.left, right: r.right, width: r.width }
        }
        return out
      }, ids)
    }
    for (const c of cases) {
      ran++
      const ids = [c.row, ...c.natural, ...(c.sameEnd ?? []).flat()]
      const narrow: Record<string, Box> = await boxes(c.tree, c.width, ids)
      const roomy: Record<string, Box> = await boxes(c.tree, wide, ids)
      const row = narrow[c.row]
      if (!row) failures.push(`${c.name}: ${c.row} not painted at ${c.width}`)
      for (const id of c.natural) {
        const at = narrow[id]
        const free = roomy[id]
        if (!at || !free) {
          failures.push(`${c.name}: ${id} not painted (at ${c.width}: ${!!at}, at ${wide}: ${!!free})`)
          continue
        }
        if (Math.abs(at.width - free.width) > 0.5) failures.push(`${c.name}: ${id} width ${at.width.toFixed(2)} at ${c.width}, ${free.width.toFixed(2)} at ${wide}`)
        if (row && at.right > row.right + 0.5) failures.push(`${c.name}: ${id} ends at ${at.right.toFixed(2)}, past ${c.row}'s ${row.right.toFixed(2)}`)
      }
      for (const [a, b] of c.sameEnd ?? []) {
        const x = narrow[a]
        const y = narrow[b]
        if (!x || !y) failures.push(`${c.name}: ${a} or ${b} not painted at ${c.width}`)
        else if (Math.abs(x.right - y.right) > 0.5) failures.push(`${c.name}: ${a} ends at ${x.right.toFixed(2)}, ${b} at ${y.right.toFixed(2)}`)
      }
    }
  } finally {
    await browser.close()
    served.stop()
  }
  return { ran, failures }
}
