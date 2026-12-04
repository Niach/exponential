// #VAPP-324: the migration's engine guard over the gallery's v7 envelopes.
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { engineFindings } from "./engine-check"

const ROOT = join(__dirname, `..`, `..`, `..`, `..`, `..`, `..`)
const v7 = (id: string) => JSON.parse(readFileSync(join(ROOT, `samples/apps/v7/${id}/package.json`), `utf8`))

describe(`engineFindings`, () => {
  // #VAPP-328: standup (a named month query + the host-filled authorId) and
  // leave planner (its Text param retyped Date?) run too.
  it.each([`time-tracker`, `crm`, `standup`, `leave-planner`])(`passes the converted template %s`, async (id) => {
    expect(await engineFindings(v7(id))).toEqual([])
  })
  it(`names what keeps one from running (a Text param into a Date field)`, async () => {
    const env = v7(`leave-planner`)
    const request = env.body.actions.request
    const broken = { ...env, body: { ...env.body, actions: { ...env.body.actions, request: { ...request, params: request.params.map((p: { name: string; type: string }) => (p.name === `end` ? { ...p, type: `Text?` } : p)) } } } }
    expect((await engineFindings(broken)).join(`; `)).toMatch(/typeMismatch at \/actions\/request/)
  })
  it(`fails a test whose run rolls back`, async () => {
    const env = v7(`time-tracker`)
    const broken = { ...env, body: { ...env.body, tests: [{ ...env.body.tests[0], expect: { outcome: `rolledBack`, code: `require` } }] } }
    expect((await engineFindings(broken))[0]).toMatch(/committed, expected rolledBack/)
  })
})
