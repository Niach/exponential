import { afterEach, beforeAll, describe, expect, it, vi } from "vitest"
import { TRPCError } from "@trpc/server"
import { partialForgeForTests, setForgeForTests, type ForgeRepo } from "@/lib/ecode/forge"
import { patchPullDescription } from "@/lib/trpc/pr-update"

// #EXP-2192: the repository row's provider picks the forge.
const rows = vi.hoisted(() => ({ provider: `github` as string, asked: [] as unknown[] }))
vi.mock(`@/lib/ecode/provider-config`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/ecode/provider-config")>()),
  forgeRepoOf: async (repo: { id?: string | null; fullName: string }, token?: string | null) => {
    rows.asked.push(repo)
    return { id: repo.id ?? ``, fullName: repo.fullName, ...(rows.provider === `ecode` ? { provider: `ecode` } : {}), token }
  },
}))

// #EXP-2951: `forgeFor` loads the GitHub forge through a dynamic import, whose
// graph took 2.4 s of the first test's 5 s cold on an idle machine. Load it
// once here, with its own budget.
beforeAll(async () => {
  await import(`@/lib/ecode/forge-github`)
}, 60_000)

// FEED-74: `exponential_pr_update` answered "GitHub update failed:" with
// nothing after the colon on a 500 with an empty body. The wrapper names the
// HTTP status and the formatter's text is never empty.

const headers = new Headers({ "x-github-request-id": `1234:ABCD` })

function response(status: number, text: string) {
  return {
    ok: status >= 200 && status < 300,
    status,
    headers,
    text: async () => text,
    json: async () => JSON.parse(text),
  }
}

async function failure(status: number, text: string): Promise<TRPCError> {
  vi.stubGlobal(`fetch`, vi.fn(async () => response(status, text)))
  const err = await patchPullDescription({
    repositoryId: `repo-1`,
    repoFullName: `o/r`,
    prNumber: 977,
    token: `tok`,
    fields: { body: `report` },
  }).catch((e: unknown) => e)
  expect(err).toBeInstanceOf(TRPCError)
  return err as TRPCError
}

describe(`patchPullDescription`, () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it(`names the status and GitHub's request id on a 5xx with an empty body`, async () => {
    const err = await failure(500, ``)
    expect(err.code).toBe(`INTERNAL_SERVER_ERROR`)
    expect(err.message).toBe(
      `GitHub update failed (HTTP 500): empty response body (request 1234:ABCD)`
    )
  })

  it(`carries GitHub's validation detail on a 422`, async () => {
    const err = await failure(
      422,
      JSON.stringify({
        message: `Validation Failed`,
        errors: [{ resource: `PullRequest`, field: `body`, code: `too_long` }],
      })
    )
    expect(err.code).toBe(`PRECONDITION_FAILED`)
    expect(err.message).toBe(
      `GitHub refused the update: Validation Failed: PullRequest.body too_long`
    )
  })

  it(`maps 404 onto NOT_FOUND`, async () => {
    const err = await failure(404, `{"message":"Not Found"}`)
    expect(err.code).toBe(`NOT_FOUND`)
  })

  it(`a hosted repo's PR is updated on eCode's forge, never GitHub's (#EXP-2192)`, async () => {
    rows.provider = `ecode`
    const seen: ForgeRepo[] = []
    const update = vi.fn(async () => {})
    setForgeForTests((repo) => {
      seen.push(repo)
      return repo.provider === `ecode` ? partialForgeForTests({ kind: `ecode`, update }) : null
    })
    const github = vi.fn()
    vi.stubGlobal(`fetch`, github)
    await patchPullDescription({ repositoryId: `repo-1`, repoFullName: `team/app`, prNumber: 3, token: ``, fields: { title: `T` } })
    expect(rows.asked.at(-1)).toEqual({ id: `repo-1`, fullName: `team/app` })
    expect(seen.map((repo) => repo.provider)).toEqual([`ecode`])
    expect(update).toHaveBeenCalledWith(expect.objectContaining({ provider: `ecode` }), { number: 3, title: `T`, body: undefined })
    expect(github).not.toHaveBeenCalled()
    setForgeForTests(null)
    rows.provider = `github`
  })
})
