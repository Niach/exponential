// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest"

// #EXP-2597 (eagent tree.json): a session's child on a parent branch that
// never reached origin is refused with the push hint; a published branch,
// no branch, no repository or an unreadable forge pass. #FEED-362: a branch
// on a linked home (repo-home cutover: a hosted row whose sync.url names the
// session's GitHub repo, or the reverse) counts as published.

type Row = { id: string; teamId: string; fullName: string; provider: string; remoteUrl: string | null; sync: unknown }
const gh: Row = { id: `r1`, teamId: `t1`, fullName: `Niach/exponential`, provider: `github`, remoteUrl: null, sync: { mode: `none` } }
const hosted: Row = {
  id: `r2`,
  teamId: `t1`,
  fullName: `exponential/exponential`,
  provider: `ecode`,
  remoteUrl: `exp://exponential/exponential`,
  sync: { mode: `none`, url: `https://github.com/Niach/exponential.git` },
}
const other: Row = { id: `r3`, teamId: `t1`, fullName: `Niach/other`, provider: `github`, remoteUrl: null, sync: { mode: `none` } }

const state = vi.hoisted(() => ({
  rows: [] as Row[],
  branches: {} as Record<string, string | null | Error>,
}))

vi.mock(`@/db/connection`, () => ({
  db: {
    select: () => ({
      from: () => ({
        where: () => ({
          // First call reads the session's repo by id (rows[0]); the second the team's rows.
          limit: async (n: number) => (n === 1 ? state.rows.slice(0, 1) : state.rows),
        }),
      }),
    }),
  },
}))
vi.mock(`@/lib/ecode/provider-config`, () => ({ forgeRepoOf: async (repo: { id: string; fullName: string }) => repo }))
vi.mock(`@/lib/ecode/forge`, () => ({
  forgeFor: async () => ({
    readBranch: async (at: { id: string }) => {
      const sha = state.branches[at.id] ?? null
      if (sha instanceof Error) throw sha
      return sha
    },
  }),
}))

const { assertParentBranchPublished, PARENT_BRANCH_UNPUBLISHED, linkedHomes, repoAddress } = await import(`./parent-branch`)

describe(`#EXP-2597 assertParentBranchPublished`, () => {
  beforeEach(() => {
    state.rows = [gh, other]
    state.branches = { r1: `abc` }
  })

  it(`refuses a branch that is not on origin, naming the push`, async () => {
    state.branches = {}
    await expect(assertParentBranchPublished({ branch: `exp/session-1a2b3c4d`, repositoryId: `r1` })).rejects.toThrow(
      PARENT_BRANCH_UNPUBLISHED(`exp/session-1a2b3c4d`)
    )
  })

  it(`passes a published branch`, async () => {
    await expect(assertParentBranchPublished({ branch: `exp/session-1a2b3c4d`, repositoryId: `r1` })).resolves.toBeUndefined()
  })

  it(`passes with nothing to check or a forge that cannot answer`, async () => {
    state.branches = {}
    await expect(assertParentBranchPublished({ branch: null, repositoryId: `r1` })).resolves.toBeUndefined()
    await expect(assertParentBranchPublished({ branch: `exp/x`, repositoryId: null })).resolves.toBeUndefined()
    state.rows = []
    await expect(assertParentBranchPublished({ branch: `exp/x`, repositoryId: `r1` })).resolves.toBeUndefined()
    state.rows = [gh]
    state.branches = { r1: new Error(`rate limited`) }
    await expect(assertParentBranchPublished({ branch: `exp/x`, repositoryId: `r1` })).resolves.toBeUndefined()
  })

  it(`#FEED-362 passes a branch pushed to the hosted home after a cutover, either direction`, async () => {
    state.rows = [gh, hosted, other]
    state.branches = { r2: `def` }
    await expect(assertParentBranchPublished({ branch: `exp/session-eb6bed3e`, repositoryId: `r1` })).resolves.toBeUndefined()
    state.rows = [hosted, gh, other]
    state.branches = { r1: `def` }
    await expect(assertParentBranchPublished({ branch: `exp/session-eb6bed3e`, repositoryId: `r2` })).resolves.toBeUndefined()
  })

  it(`#FEED-362 never counts an unrelated repository of the team`, async () => {
    state.rows = [gh, hosted, other]
    state.branches = { r3: `zzz` }
    await expect(assertParentBranchPublished({ branch: `exp/x`, repositoryId: `r1` })).rejects.toThrow(PARENT_BRANCH_UNPUBLISHED(`exp/x`))
  })
})

describe(`#FEED-362 linked homes`, () => {
  it(`normalizes remotes`, () => {
    expect(repoAddress(`https://github.com/Niach/exponential.git`)).toBe(`github.com/niach/exponential`)
    expect(repoAddress(`git@github.com:Niach/exponential.git`)).toBe(`github.com/niach/exponential`)
    expect(repoAddress(`https://x-access-token@github.com/Niach/exponential/`)).toBe(`github.com/niach/exponential`)
    expect(repoAddress(`exp://exponential/exponential`)).toBe(`exponential/exponential`)
    expect(repoAddress(null)).toBeNull()
  })

  it(`links the session's row first, then rows whose sync names it (or it names)`, () => {
    expect(linkedHomes(gh as never, [gh, hosted, other] as never).map((r) => r.id)).toEqual([`r1`, `r2`])
    expect(linkedHomes(hosted as never, [gh, hosted, other] as never).map((r) => r.id)).toEqual([`r2`, `r1`])
    expect(linkedHomes(other as never, [gh, hosted, other] as never).map((r) => r.id)).toEqual([`r3`])
  })
})
