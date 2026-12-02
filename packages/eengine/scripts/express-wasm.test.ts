// #VAPP-317: eengine-core's wasm build (crate eengine-express-wasm) replays
// every express-*.json case (src/express-replay.ts) and stays inside its
// size budget (≤ 500 KB gzip). Build it first:
// scripts/build-eengine-express-wasm.sh (repo root) → packages/eengine/wasm/,
// or point EENGINE_EXPRESS_WASM at another wasm-bindgen `--target web` output.
// Runs in release-suite.yml (`eengine-express-wasm`), never in the PR gate.
import { expect, test } from "bun:test"
import { existsSync } from "node:fs"
import { join, resolve } from "node:path"
import { gzipSync } from "node:zlib"

import { expressEngine, type ExpressWasm } from "../src/express"
import { replayExpress } from "../src/express-replay"

const dir = resolve(process.env.EENGINE_EXPRESS_WASM ?? join(import.meta.dir, `../wasm`))
const glue = join(dir, `eengine_express_wasm.js`)
if (!existsSync(glue)) throw new Error(`${glue} is missing: run scripts/build-eengine-express-wasm.sh first`)

const bytes = await Bun.file(join(dir, `eengine_express_wasm_bg.wasm`)).arrayBuffer()
const wasm = await import(glue)
wasm.initSync({ module: bytes })
const engine = expressEngine(wasm as ExpressWasm)

test(`the wasm stays inside 500 KB gzipped`, () => {
  const gz = gzipSync(new Uint8Array(bytes), { level: 9 }).byteLength
  console.log(`eengine-express wasm: ${bytes.byteLength} bytes, ${gz} gzipped`)
  expect(gz).toBeLessThanOrEqual(500 * 1024)
})

test(`engine 1`, () => expect(engine.engine).toBe(1))

replayExpress(() => engine)
