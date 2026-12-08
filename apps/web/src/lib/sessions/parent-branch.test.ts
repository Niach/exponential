// @vitest-environment node
import { beforeEach, describe, expect, it, vi } from "vitest"

// #EXP-2597 (eagent tree.json): a session's child on a parent branch that
// never reached origin is refused with the push hint; a published branch,
// no branch, no repository or an unreadable forge pass.

const state = vi.hoisted(() => ({ repo: [{ id: `r1`, fullName: `o/r` }] as unknown[], sha: `abc` as string | null | Error }))

vi.mock(`@/db/connection`, () => ({
  db: { select: () => ({ from: () => ({ where: () => ({ limit: async () => state.repo }) }) }) },
}))
vi.mock(`@/lib/ecode/provider-config`, () => ({ forgeRepoOf: async (repo: { id: string; fullName: string }) => repo }))
vi.mock(`@/lib/ecode/forge`, () => ({
  forgeFor: async () => ({
    readBranch: async () => {
      if (state.sha instanceof Error) throw state.sha
      return state.sha
    },
  }),
}))

const { assertParentBranchPublished, PARENT_BRANCH_UNPUBLISHED } = await import(`./parent-branch`)

describe(`#EXP-2597 assertParentBranchPublished`, () => {
  beforeEach(() => {
    state.repo = [{ id: `r1`, fullName: `o/r` }]
    state.sha = `abc`
  })

  it(`refuses a branch that is not on origin, naming the push`, async () => {
    state.sha = null
    await expect(assertParentBranchPublished({ branch: `exp/session-1a2b3c4d`, repositoryId: `r1` })).rejects.toThrow(
      PARENT_BRANCH_UNPUBLISHED(`exp/session-1a2b3c4d`)
    )
  })

  it(`passes a published branch`, async () => {
    await expect(assertParentBranchPublished({ branch: `exp/session-1a2b3c4d`, repositoryId: `r1` })).resolves.toBeUndefined()
  })

  it(`passes with nothing to check or a forge that cannot answer`, async () => {
    state.sha = null
    await expect(assertParentBranchPublished({ branch: null, repositoryId: `r1` })).resolves.toBeUndefined()
    await expect(assertParentBranchPublished({ branch: `exp/x`, repositoryId: null })).resolves.toBeUndefined()
    state.repo = []
    await expect(assertParentBranchPublished({ branch: `exp/x`, repositoryId: `r1` })).resolves.toBeUndefined()
    state.repo = [{ id: `r1`, fullName: `o/r` }]
    state.sha = new Error(`rate limited`)
    await expect(assertParentBranchPublished({ branch: `exp/x`, repositoryId: `r1` })).resolves.toBeUndefined()
  })
})
