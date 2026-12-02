// #VAPP-324: the migration's engine guard over the gallery's v7 envelopes.
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { engineFindings } from "./engine-check"

const ROOT = join(__dirname, `..`, `..`, `..`, `..`, `..`, `..`)
const v7 = (id: string) => JSON.parse(readFileSync(join(ROOT, `samples/apps/v7/${id}/package.json`), `utf8`))

describe(`engineFindings`, () => {
  it(`passes a converted template that runs (time tracker, CRM)`, async () => {
    expect(await engineFindings(v7(`time-tracker`))).toEqual([])
    expect(await engineFindings(v7(`crm`))).toEqual([])
  })
  it(`names what keeps one from running (leave planner: a Text param into a Date field)`, async () => {
    const found = await engineFindings(v7(`leave-planner`))
    expect(found.length).toBeGreaterThan(0)
  })
  it(`fails a test whose run rolls back`, async () => {
    const env = v7(`time-tracker`)
    const broken = { ...env, body: { ...env.body, tests: [{ ...env.body.tests[0], expect: { outcome: `rolledBack`, code: `require` } }] } }
    expect((await engineFindings(broken))[0]).toMatch(/committed, expected rolledBack/)
  })
})
