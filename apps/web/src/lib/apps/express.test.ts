import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { FORMAT6_RETIRED, expressIssue, versionWrite } from "@/lib/apps/express"

// #VAPP-324: what a version write stores until the cutover.
const ROOT = join(__dirname, `..`, `..`, `..`, `..`, `..`)
const sample = (id: string) => JSON.parse(readFileSync(join(ROOT, `samples/apps/${id}.app.json`), `utf8`)).package
const v7 = (id: string) => JSON.parse(readFileSync(join(ROOT, `samples/apps/v7/${id}/package.json`), `utf8`))

describe(`versionWrite`, () => {
  it(`a format 7 envelope is stored as is`, async () => {
    const env = v7(`time-tracker`)
    const w = await versionWrite(env)
    expect(w.envelope.hash).toBe(env.hash)
    expect(w.package6).toBeNull()
  })

  it(`an unsigned envelope gets its content address stamped`, async () => {
    const { hash: _h, signature: _s, ...rest } = v7(`leave-planner`)
    const w = await versionWrite(rest)
    expect(w.envelope.hash).toMatch(/^blake3:[0-9a-f]{64}$/)
  })

  it(`a format 6 package converts; dropped tests come back as warnings`, async () => {
    const w = await versionWrite(sample(`time-tracker`))
    expect(w.envelope).toMatchObject({ format: `exponential-app`, version: 7 })
    expect(w.package6).toEqual(sample(`time-tracker`))
    expect(w.warnings.map((x) => x.code)).toContain(`testDropped:testAccess`)
  })

  it(`a format 6 package whose ACTIONS lose something is refused, naming the issue`, async () => {
    // #VAPP-328: standup's month-query read converts now; a read of plain surface state does not.
    const std = sample(`standup`)
    const pkg = { ...std, actions: { ...std.actions, post: { ...std.actions.post, steps: [{ require: `size(orElse(data.draft.today, '')) > 0`, message: `x` }, ...std.actions.post.steps] } }, tests: [] }
    await expect(versionWrite(pkg)).rejects.toThrow(/surfaceVar/)
  })

  // #VAPP-327: a format 7 write runs App Express's checker, not only the envelope and IR schema.
  it(`a format 7 envelope the checker refuses is refused, naming the finding`, async () => {
    const { hash: _h, signature: _s, ...env } = v7(`time-tracker`)
    const body = env.body as { records: Record<string, { fields: Record<string, unknown> }>; actions: Record<string, unknown> }
    const kind = Object.keys(body.records)[0]!
    // Schema-valid IR, but a Text literal into every field of an insert: a type error only the checker sees.
    const fields = Object.fromEntries(Object.keys(body.records[kind]!.fields).map((f) => [f, `"text"`]))
    const bad = { ...env, body: { ...body, actions: { ...body.actions, broken: { params: [], uses: [], steps: [{ op: `insert`, kind, fields: { ...fields, nope: `1` } }] } } } }
    await expect(versionWrite(bad)).rejects.toThrow(/refused by the checker: .* at \/actions\/broken/)
  })

  it(`a wrong content address is refused`, async () => {
    expect(await expressIssue({ ...v7(`crm`), hash: `blake3:${`0`.repeat(64)}` })).toMatch(/hash/)
    expect(await expressIssue({ formatVersion: 6 })).toBe(FORMAT6_RETIRED)
  })
})

describe(`mergeKind (records service, until the cutover)`, async () => {
  const { mergeKind } = await import(`@/lib/apps/records-service`)
  it(`keeps format 6 field constraints and refs on the fields both declare`, () => {
    const seven = { schema: { type: `object`, properties: { email: { type: `string` }, owner: { type: `string` }, added: { type: `number` } } }, title: `Lead` }
    const six = { schema: { type: `object`, properties: { email: { type: `string`, maxLength: 40 }, owner: { type: `string` } } }, refs: { owner: `member` } }
    expect(mergeKind(seven, six)).toEqual({
      schema: { type: `object`, properties: { email: { type: `string`, maxLength: 40 }, owner: { type: `string` }, added: { type: `number` } } },
      title: `Lead`,
      refs: { owner: `member` },
    })
    expect(mergeKind(seven, undefined)).toBe(seven)
  })
})

// #VAPP-328: the package cap is a WRITE rule. The flag-day migration (no
// one's write) publishes an envelope its conversion grew past it, with the
// warning `overCap`; every person's or agent's save is still refused.
describe(`the package cap (flag day vs writes)`, async () => {
  const { APP_PACKAGE_MAX_BYTES } = await import(`@exp/domain-contract/apps`)
  const { convertStored } = await import(`@/lib/apps/express-migrate`)
  // Grown by its templates, like prod's `arbeitsstunden` (132,563 B in format 6, 134,539 B converted).
  const tt = sample(`time-tracker`)
  const big = { ...tt, templates: { ...tt.templates, pad: { components: [{ id: `root`, component: `Text`, text: `x`.repeat(APP_PACKAGE_MAX_BYTES) }] } } }

  it(`the migration converts an over-cap app with the warning overCap: <bytes>`, async () => {
    const c = await convertStored(big, null)
    if (`error` in c) throw new Error(c.error)
    const bytes = new TextEncoder().encode(JSON.stringify(c.envelope)).byteLength
    expect(bytes).toBeGreaterThan(APP_PACKAGE_MAX_BYTES)
    expect(c.warnings).toContainEqual({ path: `/`, code: `overCap`, detail: String(bytes) })
    expect(await expressIssue(c.envelope, { cap: false })).toBeNull()
  })

  it(`a later save of it (envelope or format 6) is refused with the cap's message`, async () => {
    const c = await convertStored(big, null)
    if (`error` in c) throw new Error(c.error)
    await expect(versionWrite(c.envelope)).rejects.toThrow(/the cap is 131072: simplify it/)
    await expect(versionWrite(big)).rejects.toThrow(/the cap is 131072/)
  })
})
