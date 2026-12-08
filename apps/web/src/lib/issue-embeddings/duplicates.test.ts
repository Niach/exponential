import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`./embedder`, () => ({ embedText: vi.fn(), embedderConfigured: () => false }))

import { similarOpenIssues, type SimilarIssuesBackend } from "./duplicates"

const backend = (over: Partial<SimilarIssuesBackend> = {}): SimilarIssuesBackend => ({
  available: async () => true,
  embed: async () => new Float32Array(384),
  nearest: vi.fn(async () => [
    { issueId: `b`, distance: 0.05 },
    { issueId: `a`, distance: 0.12 },
  ]),
  rows: async () => [
    { id: `a`, identifier: `EXP-1`, title: `One` },
    { id: `b`, identifier: `EXP-2`, title: `Two` },
  ],
  ...over,
})

describe(`similarOpenIssues (#EXP-2578)`, () => {
  const input = { scope: { teamId: `t` }, title: `Login`, description: `Safari` }

  it(`answers the nearest open issues in the backend's order`, async () => {
    const fake = backend()
    expect(await similarOpenIssues({ ...input, exclude: [`p`] }, fake)).toEqual([
      { id: `b`, identifier: `EXP-2`, title: `Two`, distance: 0.05 },
      { id: `a`, identifier: `EXP-1`, title: `One`, distance: 0.12 },
    ])
    expect(fake.nearest).toHaveBeenCalledWith(expect.any(Float32Array), { teamId: `t` }, expect.objectContaining({ k: 3, maxDistance: 0.2 }))
  })

  it(`no embedder, no vector in time or a failure = null (file as before)`, async () => {
    expect(await similarOpenIssues(input, backend({ available: async () => false }))).toBeNull()
    expect(await similarOpenIssues(input, backend({ embed: async () => null }))).toBeNull()
    expect(await similarOpenIssues(input, backend({ embed: () => new Promise(() => {}) }), 10)).toBeNull()
    expect(await similarOpenIssues(input, backend({ rows: async () => { throw new Error(`db`) } }))).toBeNull()
  })
})
