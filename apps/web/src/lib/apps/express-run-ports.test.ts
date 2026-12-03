// #VAPP-340: the web serves the `exponential` port to format 7 apps
// (express-host.json `portCallCases`/`outboxCases`): a converted
// linear-sync-shaped app's `start(device)` calls `exponential.sessions.send`,
// gated BEFORE the commit (the grants or the consent card), run as the viewer
// after it, before the ui effects; a `read` op answers during the run (the
// replay); no gate = `portUnavailable` (the browser check's runner).
import { describe, expect, test } from "vitest"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { convertPackage6, envelopeHash } from "@exponential_app/eui/host/package7"
import { expressEngine, type ExpressWasm } from "@exp/eengine/express"
import * as wasm from "@exp/eengine/wasm/eengine_express_wasm.js"
import type { HostCall } from "@exp/eengine/express-host"
import { expressApp, runExpressAction, type CommitWrite, type ExpressRunDeps } from "./express-run"
import { engineFindings } from "./express-migrate/engine-check"

wasm.initSync({ module: readFileSync(resolve(__dirname, `../../../../../packages/eengine/wasm/eengine_express_wasm_bg.wasm`)) })
const engine = expressEngine(wasm as unknown as ExpressWasm)

const APP = `0b5c9a52-6f43-4c1e-9a8e-2f7c2d1e3a41`
const DEVICE = `4b3c2d1e-0f9a-4b8c-8d7e-6f5a4b3c2d1e`

/** A format 6 package shaped like prod's linear-sync: one action, one Exponential call. */
export const LINEAR_SYNC_6 = {
  formatVersion: 6,
  id: `acme.linear-sync`,
  name: `Linear sync`,
  version: `1.0.0`,
  catalogId: `https://ui.exponential.at/catalogs/exponential-app/v1`,
  templates: {},
  functions: [`records_*`, `exponential_sessions_send`, `exponential_issues_list`],
  records: { run: { schema: { type: `object`, properties: { device: { type: `string` } } } } },
  actions: {
    start: {
      params: { type: `object`, required: [`device`], properties: { device: { type: `string` } } },
      steps: [
        { records_upsert: { kind: `run`, data: { device: `params.device` } } },
        { call: `exponential_sessions_send`, args: { deviceId: `params.device`, text: `'Sync Linear now'` } },
        { call: `harness_toast`, args: { message: `'Started'` } },
      ],
    },
    count: {
      params: { type: `object`, properties: {} },
      steps: [
        { call: `exponential_issues_list`, args: { search: `'sync'`, limit: 5 }, result: `found` },
        { call: `exponential_issues_list`, args: { search: `'linear'`, limit: 5 }, result: `again` },
        { call: `harness_toast`, args: { message: `'Counted'` } },
      ],
    },
  },
}

function converted() {
  const c = convertPackage6({ package: LINEAR_SYNC_6 })
  return { ...c, envelope: { ...c.envelope, hash: envelopeHash(c.envelope) } }
}

function harness(opts: { refuse?: string; callError?: string; serve?: boolean } = {}) {
  const log: string[] = []
  const commits: CommitWrite[][] = []
  const gated: HostCall[] = []
  const called: HostCall[] = []
  const failures: string[] = []
  const deps: ExpressRunDeps = {
    engine,
    rows: [],
    commit: async (writes) => {
      log.push(`commit`)
      commits.push(writes)
    },
    ui: (e) => log.push(`ui:${e.op}`),
    failed: (m) => {
      log.push(`failed`)
      failures.push(m)
    },
    device: `web-test`,
    now: () => new Date(`2026-12-03T10:00:00.000Z`),
    rand: () => `ab`.repeat(32),
    writeId: () => `11111111-2222-4333-8444-555555555555`,
    ...(opts.serve === false
      ? {}
      : {
          gate: async (c: HostCall) => {
            log.push(`gate:${c.function}`)
            gated.push(c)
            return opts.refuse ?? null
          },
          call: async (c: HostCall) => {
            log.push(`call:${c.function}`)
            called.push(c)
            if (opts.callError) throw new Error(opts.callError)
            return c.function === `exponential_issues_list` ? { issues: [], total: 0 } : { id: `s1` }
          },
        }),
  }
  return { deps, log, commits, gated, called, failures }
}

describe(`the exponential port on the web (#VAPP-340)`, () => {
  test(`the converted app is clean and the migration guard passes it`, async () => {
    const c = converted()
    expect(c.issues).toEqual([])
    expect(c.envelope.requires).toEqual([`exponential`])
    expect(await engineFindings(c.envelope)).toEqual([])
  })

  test(`start(device) gates sessions.send before the commit, runs it after, then the toast`, async () => {
    const app = expressApp(converted().envelope)!
    const h = harness()
    const result = await runExpressAction(app, APP, `start`, { device: DEVICE }, h.deps)
    expect(h.failures).toEqual([])
    expect(h.log).toEqual([`gate:exponential_sessions_send`, `commit`, `call:exponential_sessions_send`, `ui:toast`])
    // The device id: #VAPP-337 keeps a Text uuid that names no stored row as it is.
    expect(h.called).toEqual([{ function: `exponential_sessions_send`, args: { deviceId: expect.any(String), text: `Sync Linear now` } }])
    expect(`ok` in result && result.calls).toEqual(h.called)
  })

  test(`a refused call lands nothing`, async () => {
    const app = expressApp(converted().envelope)!
    const h = harness({ refuse: `exponential_sessions_send was not allowed` })
    await runExpressAction(app, APP, `start`, { device: DEVICE }, h.deps)
    expect(h.log).toEqual([`gate:exponential_sessions_send`, `failed`])
    expect(h.commits).toEqual([])
    expect(h.failures).toEqual([`exponential_sessions_send was not allowed`])
  })

  test(`a failed call is the action's failure and skips the ui effects`, async () => {
    const app = expressApp(converted().envelope)!
    const h = harness({ callError: `Device is offline` })
    await runExpressAction(app, APP, `start`, { device: DEVICE }, h.deps)
    expect(h.log).toEqual([`gate:exponential_sessions_send`, `commit`, `call:exponential_sessions_send`, `failed`])
    expect(h.failures).toEqual([`Device is offline`])
  })

  test(`without a gate the port stays unavailable and nothing lands`, async () => {
    const app = expressApp(converted().envelope)!
    const h = harness({ serve: false })
    await runExpressAction(app, APP, `start`, { device: DEVICE }, h.deps)
    expect(h.commits).toEqual([])
    expect(h.failures).toEqual([`portUnavailable`])
  })

  test(`reads answer during the run: each one gated and run once, in order`, async () => {
    const app = expressApp(converted().envelope)!
    const h = harness()
    const result = await runExpressAction(app, APP, `count`, {}, h.deps)
    expect(h.failures).toEqual([])
    expect(`ok` in result).toBe(true)
    expect(h.called).toEqual([
      { function: `exponential_issues_list`, args: { search: `sync`, limit: 5 } },
      { function: `exponential_issues_list`, args: { search: `linear`, limit: 5 } },
    ])
    expect(h.log.at(-1)).toBe(`ui:toast`)
  })
})
