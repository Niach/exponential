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

  it(`after the cutover a format 6 write is refused`, async () => {
    await expect(versionWrite(sample(`time-tracker`))).rejects.toThrow(FORMAT6_RETIRED)
  })

  it(`a wrong content address is refused`, async () => {
    expect(await expressIssue({ ...v7(`crm`), hash: `blake3:${`0`.repeat(64)}` })).toMatch(/hash/)
    expect(await expressIssue({ formatVersion: 6 })).toBe(FORMAT6_RETIRED)
  })
})
