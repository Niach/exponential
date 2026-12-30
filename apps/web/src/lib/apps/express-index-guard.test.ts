// VAPP-360: format 6 read `rows[0]` of an empty list as null, engine 1
// refuses it (`index`) and rolls the action back. The converted habit app (the
// shape of the published "ripped": today's row by id, the streak row's fields)
// logs on the committed engine whatever is stored. And a converted patch keeps
// the optional values its caller left out.
import { describe, expect, test } from "vitest"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { convertPackage6, envelopeHash } from "@exponential_app/eui/host/package7"
import { expressEngine, type ExpressWasm } from "@exp/eengine/express"
import * as wasm from "@exp/eengine/wasm/eengine_express_wasm.js"
import type { StoredRow } from "@exp/eengine/express-host"
import { expressApp, runExpressAction, type CommitWrite } from "@exp/eengine/express-run"
import { engineFindings } from "./express-migrate/engine-check"

wasm.initSync({ module: readFileSync(resolve(__dirname, `../../../../../packages/eengine/wasm/eengine_express_wasm_bg.wasm`)) })
const engine = expressEngine(wasm as unknown as ExpressWasm)

const convert = JSON.parse(readFileSync(resolve(__dirname, `../../../../../packages/eengine/fixtures/express-convert.json`), `utf8`)) as { cases: { id: string; input: { package: unknown } }[] }
const package6 = (id: string) => convert.cases.find((c) => c.id === id)!.input.package

const APP = `0b5c9a52-6f43-4c1e-9a8e-2f7c2d1e3a41`
const TODAY = `2026-12-22`
const row = (n: number, kind: string, data: Record<string, unknown>) =>
  ({ id: `00000000-0000-4000-8000-00000000000${n}`, kind, data, createdAt: `2026-12-20T10:00:00.000Z`, updatedAt: `2026-12-20T10:00:00.000Z` }) as unknown as StoredRow

async function run(id: string, action: string, args: Record<string, unknown>, rows: StoredRow[]) {
  const c = convertPackage6({ package: package6(id) })
  expect(c.issues).toEqual([])
  const envelope = { ...c.envelope, hash: envelopeHash(c.envelope) } as Record<string, unknown>
  expect(await engineFindings(envelope)).toEqual([])
  const commits: CommitWrite[][] = []
  const failures: string[] = []
  const out = await runExpressAction(expressApp(envelope)!, APP, action, args, {
    engine,
    rows,
    commit: async (writes) => void commits.push(writes),
    ui: () => {},
    failed: (m) => void failures.push(m),
    device: `web-test`,
    now: () => new Date(`${TODAY}T10:00:00.000Z`),
    inputs: () => ({ today: TODAY, me: `u1` }),
  })
  expect(failures).toEqual([])
  expect(out).toHaveProperty(`ok`)
  return commits.flat().map((w) => ({ op: w.op, kind: (w as { kind?: string }).kind, data: (w as { data?: unknown }).data }))
}

const log = (rows: StoredRow[]) => run(`index-guards`, `logWaist`, { cm: 80 }, rows)

describe(`a converted app reads past a list's end as null (VAPP-360)`, () => {
  test(`logs into an empty store`, async () => {
    const writes = await log([])
    expect(writes).toHaveLength(2)
    expect(writes.map((w) => w.data)).toEqual(expect.arrayContaining([{ date: TODAY, cm: 80 }, { days: 1, best: 1, last: 0 }]))
  })
  test(`logs a new day beside another day's row`, async () => {
    const writes = await log([row(1, `waist`, { date: `2026-12-21`, cm: 82 }), row(2, `streak`, { days: 3, best: 5 })])
    expect(writes.map((w) => w.data)).toEqual(expect.arrayContaining([{ date: TODAY, cm: 80 }]))
    expect(writes.map((w) => w.data)).toEqual(expect.arrayContaining([expect.objectContaining({ days: 4 })]))
  })
  test(`updates the same day's row`, async () => {
    const writes = await log([row(1, `waist`, { date: TODAY, cm: 82 }), row(2, `streak`, { days: 3, best: 5 })])
    expect(writes.map((w) => w.data)).toEqual(expect.arrayContaining([{ cm: 80 }]))
  })
})

// Format 6 (VAPP-206): a patch keeps what the caller left out and clears what a form emptied.
describe(`a converted patch keeps left-out values (VAPP-360)`, () => {
  const ID = `00000000-0000-4000-8000-000000000001`
  const stored = [row(1, `note`, { date: `2026-12-01`, b: 7.5, text: `old` })]
  const patch = async (action: string, args: Record<string, unknown>) => (await run(`left-out-values`, action, { id: ID, ...args }, stored)).map((w) => w.data)
  test(`a left-out optional value stays`, async () => expect(await patch(`save`, { date: `2026-12-01`, a: 6000 })).toEqual([{ a: 6000 }]))
  test(`an emptied one clears`, async () => expect(await patch(`save`, { date: `2026-12-01`, text: ``, b: `` })).toEqual([{ b: null, text: null }]))
  test(`an expression that is null keeps, a literal null clears`, async () => expect(await patch(`wipe`, {})).toEqual([{ text: `wiped` }]))
})
