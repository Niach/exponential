// #VAPP-328: the web renderer's package check ("This app needs an update")
// over every signed format 7 sample converted from a format 6 file, so a template the web would refuse fails
// the PR (the native twin: apps/desktop/crates/erechner-sample/tests/gallery_v7.rs),
// and the migration guard holds an envelope it refuses.
import { readdirSync, existsSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { rendererFindings } from "./renderer-check"

const ROOT = join(__dirname, `..`, `..`, `..`, `..`, `..`, `..`)
const V7 = join(ROOT, `samples/apps/v7`)
// The converted ones: a v7 sample beside its format 6 file (the gallery templates; the Photobook is written in format 7, erechner's are compiled desktop samples).
const ids = readdirSync(V7).filter((id) => existsSync(join(V7, id, `package.json`)) && existsSync(join(ROOT, `samples/apps/${id}.app.json`))).sort()
const v7 = (id: string) => JSON.parse(readFileSync(join(V7, id, `package.json`), `utf8`)) as Record<string, any>

describe(`the signed v7 samples`, () => {
  it(`are all there`, () => expect(ids).toEqual(expect.arrayContaining([`crm`, `leave-planner`, `standup`, `time-tracker`])))
  it.each(ids)(`%s passes the web renderer's package check`, (id) => {
    expect(rendererFindings(v7(id))).toEqual([])
  })
})

describe(`rendererFindings`, () => {
  it(`names a RecordTable whose kind the view does not source (staging, CRM before #VAPP-328)`, () => {
    const env = v7(`crm`)
    const contacts = env.body.templates.contacts
    const components = contacts.components.map((c: Record<string, unknown>) => (c.component === `RecordTable` ? { ...c, kind: `contact` } : c))
    const broken = { ...env, body: { ...env.body, templates: { ...env.body.templates, contacts: { ...contacts, components } } } }
    expect(rendererFindings(broken)).toEqual(expect.arrayContaining([expect.stringMatching(/RecordTable reads records:contact: list it in sources/)]))
  })
  it(`names a computed field that calls a function the renderer lacks (staging, leave planner's text() before #VAPP-328)`, () => {
    const env = v7(`leave-planner`)
    const leave = env.body.records.Leave
    const broken = { ...env, body: { ...env.body, records: { ...env.body.records, Leave: { ...leave, fields: { ...leave.fields, detail: { ...leave.fields.detail, computed: `nope(start)` } } } } } }
    expect(rendererFindings(broken)).toEqual(expect.arrayContaining([expect.stringMatching(/computed\/detail.*unknown function nope/)]))
  })
  it(`refuses what hostView refuses`, () => expect(rendererFindings({ format: `x` })).toEqual([`view: format`]))
})
