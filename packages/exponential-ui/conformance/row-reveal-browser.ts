// #EXP-2685: fixtures/row-reveal.json through a web renderer in headless
// Chromium: each case mounts in the harness's `?view=mount` with the last
// `forced` map as `forcedStates`, then reads the COMPUTED display of every
// `shown` / `hidden` id (shown = it and its ancestors render a box). A case
// holding a `host` step (a real pointer or focus) is the core's and the
// natives'; the web's own `:hover` / `:focus-visible` are Chromium's.

import type { Browser, Page } from "playwright"
import fixture from "../fixtures/row-reveal.json" with { type: "json" }
import { bunHarness, launchChromium, pageUrl } from "./browser-page"

interface Case {
  name: string
  tree: unknown
  steps: { forced?: Record<string, string[]>; host?: unknown }[]
  expect: { shown: string[]; hidden: string[] }
}

/** Every case's mismatches (`<case>: <id> shown|hidden`), empty when all pass. */
export async function replayRowReveal(serveScript: string): Promise<{ ran: number; failures: string[] }> {
  const served = await bunHarness(serveScript).start()
  const browser: Browser = await launchChromium()
  const failures: string[] = []
  let ran = 0
  try {
    const page = await (await browser.newContext({ viewport: { width: 480, height: 900 }, deviceScaleFactor: 1 })).newPage()
    await page.goto(pageUrl(served.baseUrl, { view: `mount` }))
    await page.waitForFunction(() => typeof (window as unknown as { __xuiMount?: unknown }).__xuiMount === `function`)
    for (const c of (fixture as unknown as { cases: Case[] }).cases) {
      if (c.steps.some((s) => s.host)) continue
      ran++
      // A pointer resting over a row is a real hover (CI's Chromium starts
      // it at the top-left, over the first row): park it below the rows.
      await page.mouse.move(470, 890)
      const forced = [...c.steps].reverse().find((s) => s.forced)?.forced
      await page.evaluate(([t, o]) => (window as unknown as { __xuiMount: (t: unknown, o: unknown) => Promise<void> }).__xuiMount(t, o), [c.tree, { width: 480, theme: `exponential`, forced }] as const)
      const painted = await page.evaluate((ids) => {
        const out: Record<string, boolean | null> = {}
        for (const id of ids) {
          const el = document.querySelector(`[data-xui-id="${id}"]`)
          out[id] = el ? el.getClientRects().length > 0 && getComputedStyle(el).display !== `none` : null
        }
        return out
      }, [...c.expect.shown, ...c.expect.hidden])
      for (const id of c.expect.shown) if (painted[id] !== true) failures.push(`${c.name}: ${id} shown (got ${painted[id]})`)
      for (const id of c.expect.hidden) if (painted[id] !== false) failures.push(`${c.name}: ${id} hidden (got ${painted[id]})`)
    }
    failures.push(...(await realInput(page, (fixture as unknown as { cases: Case[] }).cases[0]!.tree)))
  } finally {
    await browser.close()
    served.stop()
  }
  return { ran, failures }
}

/** The real pointer and keyboard on the first case's tree: a hover shows
 *  the gear and leaving hides it; a click's focus is no reveal; Tab lands
 *  on the row (its controls show), then on its gear, then on the next row,
 *  and Shift+Tab back on the row (a hidden gear is no stop); an open Menu keeps
 *  its trigger while the pointer is in the Menu. */
async function realInput(page: Page, tree: unknown): Promise<string[]> {
  const out: string[] = []
  await page.evaluate((t) => (window as unknown as { __xuiMount: (t: unknown, o: unknown) => Promise<void> }).__xuiMount(t, { width: 480, theme: `exponential` }), tree)
  const shown = (id: string) => page.evaluate((id) => {
    const el = document.querySelector(`[data-xui-id="${id}"]`)
    return !!el && el.getClientRects().length > 0 && getComputedStyle(el).display !== `none`
  }, id)
  const active = () => page.evaluate(() => document.activeElement?.closest(`[data-xui-id]`)?.getAttribute(`data-xui-id`) ?? null)
  const check = async (what: string, id: string, want: boolean) => {
    if ((await shown(id)) !== want) out.push(`real input, ${what}: ${id} ${want ? `shown` : `hidden`}`)
  }
  const away = () => page.mouse.move(470, 890)
  const title = page.locator(`[data-xui-id="s.body.title"]`)
  await title.hover()
  await check(`hovered`, `s_gear`, true)
  await check(`hovered`, `s_dot`, true)
  await away()
  await check(`the pointer left`, `s_gear`, false)
  await title.click()
  await away()
  await check(`a click's focus`, `s_gear`, false)
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
  for (let i = 0; i < 12 && (await active()) !== `s`; i++) await page.keyboard.press(`Tab`)
  if ((await active()) !== `s`) out.push(`real input: Tab never reached the row (at ${await active()})`)
  await check(`Tab on the row`, `s_gear`, true)
  await page.keyboard.press(`Tab`)
  if ((await active()) !== `s_gear`) out.push(`real input: the next Tab lands on the gear (at ${await active()})`)
  await check(`Tab on the gear`, `s_gear`, true)
  await page.keyboard.press(`Tab`)
  if ((await active()) !== `t`) out.push(`real input: then the next row (at ${await active()})`)
  await check(`Tab left the row`, `s_gear`, false)
  // Shift+Tab: the hidden gear is no stop, the row is.
  await page.keyboard.press(`Shift+Tab`)
  if ((await active()) !== `s`) out.push(`real input: Shift+Tab lands on the row (at ${await active()})`)
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
  await page.locator(`[data-xui-id="t.body.title"]`).hover()
  await page.locator(`[data-xui-id="t_more_button"]`).click()
  const item = page.locator(`[role="menuitem"]`).first()
  await item.waitFor()
  await item.hover()
  await check(`the pointer in the open Menu`, `t_more`, true)
  await page.keyboard.press(`Escape`)
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
  await away()
  await check(`the Menu closed, the pointer away`, `t_more`, false)
  return out
}
