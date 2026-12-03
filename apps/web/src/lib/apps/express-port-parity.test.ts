// #VAPP-340: the browser check's port-action parity on a converted
// linear-sync-shaped app: format 6's planned `exponential_sessions_send`
// against what the format 7 web runner releases.
import { describe, expect, test } from "vitest"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { convertPackage6, envelopeHash } from "@exponential_app/eui/host/package7"
import { expressEngine, type ExpressWasm } from "@exp/eengine/express"
import * as wasm from "@exp/eengine/wasm/eengine_express_wasm.js"
import { PARITY_UUID, callDiff, portActions, portArgs } from "./express-parity"
import { portParity } from "./express-port-parity"
import { expressApp } from "./express-run"
import { LINEAR_SYNC_6 } from "./express-linear-sync.fixture"
import tracker from "../../../../../samples/apps/v7/time-tracker/package.json"

wasm.initSync({ module: readFileSync(resolve(__dirname, `../../../../../packages/eengine/wasm/eengine_express_wasm_bg.wasm`)) })
const engine = expressEngine(wasm as unknown as ExpressWasm)

const app7 = () => {
  const c = convertPackage6({ package: LINEAR_SYNC_6 })
  return expressApp({ ...c.envelope, hash: envelopeHash(c.envelope) })!
}

describe(`port-action parity (#VAPP-340)`, () => {
  test(`portActions finds the actions that call a port; the samples have none`, () => {
    expect(portActions(app7().body).map((a) => a.action)).toEqual([`start`, `count`])
    expect(portActions(tracker.body)).toEqual([])
  })

  test(`a Text param gets a uuid`, () => {
    expect(portArgs([{ name: `device`, type: `Text` }])).toEqual({ device: PARITY_UUID })
  })

  test(`start: both paths make the same sessions.send, except what #VAPP-337 fixes`, async () => {
    const r = await portParity(engine, LINEAR_SYNC_6 as never, app7(), `0b5c9a52-6f43-4c1e-9a8e-2f7c2d1e3a41`, `u-1`, `start`, portArgs([{ name: `device`, type: `Text` }]))
    expect(r.six).toEqual({ ok: true, calls: [{ name: `exponential_sessions_send`, args: { deviceId: PARITY_UUID, text: `Sync Linear now` } }] })
    expect(r.seven.ok).toBe(true)
    expect(r.seven.calls.map((c) => c.name)).toEqual([`exponential_sessions_send`])
    // Until #VAPP-337 lands, hostArgs hexes the uuid: exactly what this pass exists to catch.
    expect(r.diff.every((d) => d.startsWith(`call 1 exponential_sessions_send.deviceId:`))).toBe(true)
  })

  test(`callDiff names the count, the function and each arg`, () => {
    expect(callDiff([{ name: `a`, args: { x: 1 } }], [])).toEqual([`calls: format 6 a ≠ format 7 none`])
    expect(callDiff([{ name: `a`, args: { x: 1, y: null } }], [{ name: `a`, args: { x: `1` } }])).toEqual([`call 1 a.x: format 6 1 (number) ≠ format 7 "1" (string)`, `call 1 a.y: format 6 null (null) ≠ format 7 (absent)`])
  })
})
