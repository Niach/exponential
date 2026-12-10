// #EXP-2685: fixtures/row-reveal.json (a Row's `revealTrailing`) through
// this renderer in headless Chromium (the shared replay,
// @exponential_app/eui/conformance/row-reveal-browser.ts).

import { expect, it } from "vitest"
import { join } from "node:path"
import { replayRowReveal } from "../../exponential-ui/conformance/row-reveal-browser"

it(`row-reveal.json: what a reveal Row hides and shows`, async () => {
  const { ran, failures } = await replayRowReveal(join(import.meta.dirname, `..`, `harness`, `serve.ts`))
  expect(failures).toEqual([])
  expect(ran).toBeGreaterThanOrEqual(5)
}, 300_000)
