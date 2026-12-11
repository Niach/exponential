// #EXP-2202: fixtures/row-meta.json (a Row's `meta` keeps its natural width)
// through this renderer in headless Chromium (the shared replay,
// @exponential_app/eui/conformance/row-meta-browser.ts).

import { expect, it } from "vitest"
import { join } from "node:path"
import { replayRowMeta } from "../../exponential-ui/conformance/row-meta-browser"

it(`row-meta.json: a long title or subtitle never squeezes a Row's meta`, async () => {
  const { ran, failures } = await replayRowMeta(join(import.meta.dirname, `..`, `harness`, `serve.ts`))
  expect(failures).toEqual([])
  expect(ran).toBeGreaterThanOrEqual(3)
}, 300_000)
