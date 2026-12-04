// #VAPP-324: the engine wasm the web lazy-loads is COMMITTED
// (packages/eengine/wasm/, scripts/build-eengine-express-wasm.sh): it is
// built from the sources in the tree (SOURCE_HASH), stays inside 500 KB
// gzipped and replays every express-*.json case.
import { expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { gzipSync } from "node:zlib"

import { expressWasmSourceHash } from "../scripts/express-wasm-source"
import { expressEngine, type ExpressWasm } from "./express"
import { replayExpress } from "./express-replay"
import * as wasm from "../wasm/eengine_express_wasm.js"

const dir = join(import.meta.dir, `../wasm`)
const bytes = readFileSync(join(dir, `eengine_express_wasm_bg.wasm`))
wasm.initSync({ module: bytes })
const engine = expressEngine(wasm as unknown as ExpressWasm)

test(`the committed wasm is built from the tree's sources (else run scripts/build-eengine-express-wasm.sh)`, () => {
  expect(readFileSync(join(dir, `SOURCE_HASH`), `utf8`).trim()).toBe(expressWasmSourceHash(join(import.meta.dir, `../../..`)))
})

test(`the committed wasm stays inside 500 KB gzipped`, () => {
  expect(gzipSync(bytes, { level: 9 }).byteLength).toBeLessThanOrEqual(500 * 1024)
})

replayExpress(() => engine)

// #VAPP-337: express-host.json `screenCases`: `screenForms: true` = each
// outbox entry carries `screenArgs` (Dec a number, Ref the stored uuid).
test(`screenForms: the outbox carries the screens' forms`, async () => {
  const host = (await import(`../fixtures/express-host.json`, { with: { type: `json` } })).default as any
  for (const c of host.screenCases) {
    const invocation = { action: c.action, args: c.args, origin: `gesture` as const, now: `2026-12-03T09:00:00.000Z`, rand: `0`.repeat(64), device: `d` }
    for (const screenForms of [true, false]) {
      const got = engine.run({ package: `p`, body: host.body, state: c.state, invocation, screenForms }, () => ({ error: `portUnavailable` }))
      if (got.outcome !== `committed`) throw new Error(`${c.id}: ${JSON.stringify(got)}`)
      const want = c.expect.map((e: Record<string, unknown>) => (screenForms ? e : { port: e.port, op: e.op, args: e.args }))
      expect(got.outbox.map(({ key: _key, ...e }) => e), c.id).toEqual(want)
    }
  }
})
