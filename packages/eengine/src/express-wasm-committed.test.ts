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
