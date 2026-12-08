import { describe, expect, it, vi } from "vitest"
import { idRefusal, type IdKind } from "@exp/emcp/ids"

// #EXP-2592 (@exp/emcp ids.json): the friendly ids an argument that requires
// a UUID also takes are resolved before the call validates; the DB lookup is
// the resolver's (a fake here), the walk over the arguments is this file's.

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`./tool-groups/shared`, () => ({ resolveIssueId: async () => `issue-uuid` }))

const { resolveIdArgs } = await import(`./id-resolve`)

const FULL = `d634c614-0dd8-4dd9-8c39-0b54eed585ea`
const ROWS: Record<string, string[]> = {
  "session:d634c614": [FULL],
  "session:aaaaaaaa": [],
  "session:bbbbbbbb": [`bbbbbbbb-0000-4000-8000-000000000001`, `bbbbbbbb-0000-4000-8000-000000000002`],
  "repository:Niach/exponential": [`b52d5808-9045-43cf-8334-e0d0df2d4385`],
  "board:EXP": [`11111111-0000-4000-8000-000000000001`],
}
const seen: string[] = []
const resolver = {
  async one(kind: IdKind, arg: string, value: string) {
    seen.push(`${kind}:${value}`)
    const found = ROWS[`${kind}:${value}`]
    if (!found) return value
    if (found.length !== 1) throw new Error(idRefusal(kind, arg, value, found.length))
    return found[0]!
  },
}

describe(`resolveIdArgs`, () => {
  it(`resolves a verb's short session ids and leaves other arguments alone`, async () => {
    const out = await resolveIdArgs(resolver, `sessions_send`, null, { sessionId: `d634c614`, text: `d634c614`, parentId: FULL })
    expect(out).toEqual({ sessionId: FULL, text: `d634c614`, parentId: FULL })
  })

  it(`resolves owner/name, a board prefix and each element of an id array`, async () => {
    const out = await resolveIdArgs(resolver, `issues`, `list`, { repositoryId: `Niach/exponential`, boardIds: [`EXP`, FULL] })
    expect(out).toEqual({
      repositoryId: `b52d5808-9045-43cf-8334-e0d0df2d4385`,
      boardIds: [`11111111-0000-4000-8000-000000000001`, FULL],
    })
  })

  it(`refuses none or several matches without a retry hint`, async () => {
    await expect(resolveIdArgs(resolver, `sessions`, `get`, { id: `aaaaaaaa` })).rejects.toThrow(
      `id: "aaaaaaaa" names no session in your teams. Pass its full id (a UUID); retrying the same value cannot help.`
    )
    await expect(resolveIdArgs(resolver, `sessions_send`, null, { sessionId: `bbbbbbbb` })).rejects.toThrow(`matches 2 sessions`)
  })

  it(`never resolves the argument a destructive op is named by`, async () => {
    seen.length = 0
    const args = { id: `EXP` }
    expect(await resolveIdArgs(resolver, `boards`, `delete`, args)).toBe(args)
    expect(seen).toEqual([])
  })
})
