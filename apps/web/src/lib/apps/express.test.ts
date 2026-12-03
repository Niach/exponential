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
