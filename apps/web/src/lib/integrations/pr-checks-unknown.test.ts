import { beforeEach, describe, expect, it, vi } from "vitest"
import prChecks from "@exp/domain-contract/fixtures/pr-checks.json"

// #FEED-198: `state none, total 0` says WHY. Driven through the repair read
// `exponential_pr` runs, with a fake GitHub and a fake row store.
const store = vi.hoisted(() => ({
  pr: {
    id: `p1`,
    head: `feature/a`,
    base: `main`,
    state: `open`,
    checksState: `none`,
    fullName: `o/r`,
    installationId: 7,
    provider: `github`,
    repositoryId: `r1`,
    headSha: null as string | null,
    ciConfig: null,
  },
  token: `tok` as string | null,
  isChecks: (_table: unknown): boolean => false,
}))
function chain(rows: unknown[]) {
  const link: Record<string, unknown> = {
    then: (resolve: (value: unknown[]) => void) => resolve(rows),
  }
  for (const method of [`innerJoin`, `where`, `limit`, `for`]) link[method] = () => link
  return link
}
vi.mock(`@/db/connection`, () => ({
  db: {
    select: () => ({ from: (table: unknown) => chain(store.isChecks(table) ? [] : [store.pr]) }),
    delete: () => chain([]),
    transaction: async () => null,
    update: () => ({ set: () => chain([]) }),
  },
}))
vi.mock(`@/lib/trpc`, () => ({ generateTxId: vi.fn() }))
vi.mock(`@/lib/sessions/messages`, () => ({ insertMessage: vi.fn(), inSession: vi.fn() }))
const own = vi.hoisted(() => ({ checks: [] as unknown[], calls: [] as string[] }))
vi.mock(`@/lib/ci/mirror-checks`, () => ({ repairMirrorChecks: async () => [] }))
vi.mock(`@/lib/ci/own-checks`, () => ({
  ownPullRequestChecks: async (_id: string, sha: string) => {
    own.calls.push(sha)
    return own.checks
  },
}))
vi.mock(`@/lib/integrations/github-app`, () => ({
  githubApiHeaders: () => ({}),
  resolveRepoInstallationToken: async () => store.token,
}))

import { pullRequestChecks } from "@/db/schema"
import * as dbModule from "@/db/connection"
import { resetGithubClientForTests } from "@/lib/integrations/github-client"
import { partialForgeForTests, setForgeForTests } from "@/lib/ecode/forge"
import { pullRequestChecksBrief, repairPullRequestChecks, resetPrChecksForTests } from "@/lib/integrations/pr-checks"

function github(status: number, body: unknown) {
  const reply = vi.fn(async () => new Response(JSON.stringify(body), { status }))
  vi.stubGlobal(`fetch`, reply)
  return reply
}

describe(`#FEED-198: a PR with no checks says why`, () => {
  beforeEach(() => {
    vi.spyOn(console, `warn`).mockImplementation(() => undefined)
    vi.spyOn(console, `error`).mockImplementation(() => undefined)
    resetGithubClientForTests()
    resetPrChecksForTests()
    store.token = `tok`
    store.isChecks = (table) => table === pullRequestChecks
    store.pr.provider = `github`
    own.checks = []
    own.calls = []
  })

  it(`GitHub refuses the read: no_permission, the fix in the note`, async () => {
    github(403, { message: `Resource not accessible by integration` })
    expect(await pullRequestChecksBrief(`p1`)).toEqual({
      state: `none`,
      total: 0,
      failing: [],
      pending: [],
      unknown: `no_permission`,
      note: prChecks.unknownText.no_permission,
    })
  })

  it(`GitHub answers with no runs: no_runs`, async () => {
    github(200, { total_count: 0, check_runs: [] })
    expect((await pullRequestChecksBrief(`p1`)).unknown).toBe(`no_runs`)
  })

  it(`no installation reaches the repo: not_installed, and GitHub is not asked`, async () => {
    store.token = null
    const reply = github(200, {})
    expect((await pullRequestChecksBrief(`p1`)).unknown).toBe(`not_installed`)
    expect(reply).not.toHaveBeenCalled()
  })

  it(`a failed read is unreadable, not "no CI"`, async () => {
    github(404, {})
    expect((await pullRequestChecksBrief(`p1`)).unknown).toBe(`unreadable`)
  })

  it(`a throttled second op keeps the reason`, async () => {
    const reply = github(403, { message: `Resource not accessible by integration` })
    await pullRequestChecksBrief(`p1`)
    expect((await pullRequestChecksBrief(`p1`)).unknown).toBe(`no_permission`)
    expect(reply).toHaveBeenCalledTimes(1)
  })

  it(`a read that finds runs drops the reason`, async () => {
    github(200, { total_count: 0, check_runs: [] })
    await pullRequestChecksBrief(`p1`)
    github(200, {
      total_count: 1,
      check_runs: [{ name: `check`, status: `queued`, conclusion: null, head_sha: `sha1` }],
    })
    await repairPullRequestChecks(`p1`, Date.now() + 120_000)
    expect((await pullRequestChecksBrief(`p1`, { repair: false })).unknown).toBeUndefined()
  })

  // #EXP-2192: a hosted PR's reply said "No GitHub App installation reaches
  // this repo" though our CI's checks at its head were green.
  it(`a hosted PR reads our own CI's checks: never not_installed, GitHub never asked`, async () => {
    store.pr.provider = `ecode`
    store.token = null
    setForgeForTests(() => partialForgeForTests({ kind: `ecode`, readBranch: async () => `sha1`, requiredChecks: async () => [`test`] }))
    const reply = github(200, {})
    const brief = await pullRequestChecksBrief(`p1`)
    expect(brief.unknown).toBeUndefined()
    expect(brief.note).toBeUndefined()
    expect(own.calls).toEqual([`sha1`])
    expect(reply).not.toHaveBeenCalled()
    setForgeForTests(null)
  })

  // #FEED-392: #187 read success/1 with 10 required checks while its run was
  // partly done: a stored success with required names missing is repaired,
  // and the brief lists every missing required name as pending.
  it(`a hosted PR's brief names every missing required check as pending`, async () => {
    store.pr.provider = `ecode`
    store.pr.checksState = `success`
    const green = { name: `ecode typecheck`, status: `completed`, conclusion: `success`, required: true, detailsUrl: null }
    const rows = (table: unknown) => table === pullRequestChecks
    setForgeForTests(() =>
      partialForgeForTests({ kind: `ecode`, readBranch: async () => `sha1`, requiredChecks: async () => [`ecode typecheck`, `ecode test`] })
    )
    const select = vi.spyOn(dbModule.db, `select`)
    select.mockImplementation((() => ({
      from: (table: unknown) => {
        const link: Record<string, unknown> = { then: (resolve: (value: unknown[]) => void) => resolve(rows(table) ? [green] : [store.pr]) }
        for (const method of [`innerJoin`, `where`, `limit`, `for`, `orderBy`]) link[method] = () => link
        return link
      },
    })) as never)
    try {
      const brief = await pullRequestChecksBrief(`p1`)
      expect(own.calls).toEqual([`sha1`])
      expect(brief).toEqual({ state: `pending`, total: 2, failing: [], pending: [`ecode test`] })
    } finally {
      select.mockRestore()
      store.pr.checksState = `none`
      setForgeForTests(null)
    }
  })
})
