import { beforeEach, describe, expect, it, vi } from "vitest"

const h = vi.hoisted(() => ({
  resolve: vi.fn(async (..._args: unknown[]) => ({ token: `tok`, installationId: 1 }) as { token: string; installationId: number } | null),
  fetchPullFiles: vi.fn(async (repo: string, _n: number, token: string | null) => [
    { filename: `${repo}:${token ?? `anon`}`, status: `modified`, additions: 1, deletions: 0 },
  ]),
}))

vi.mock(`@/lib/integrations/github-app`, () => ({ resolveRepoInstallationTokenInfo: h.resolve }))
vi.mock(`@/lib/integrations/github-pr`, () => ({ fetchPullFiles: h.fetchPullFiles }))

const { loadPrFiles, _clearPrFilesAnswerCache } = await import(`@/lib/integrations/pr-files`)

beforeEach(() => {
  _clearPrFilesAnswerCache()
  h.resolve.mockClear()
  h.fetchPullFiles.mockClear()
})

describe(`#EXP-2863: loadPrFiles reads as the entry`, () => {
  it(`asks for a token of the entry's own installation only`, async () => {
    await loadPrFiles({ id: `r1`, fullName: `acme/app`, installationId: 7 }, 3)
    expect(h.resolve).toHaveBeenCalledWith(`acme/app`, { fallbackInstallationId: 7, sameInstallation: true })
    expect(h.fetchPullFiles).toHaveBeenCalledWith(`acme/app`, 3, `tok`)
  })

  it(`names the repository by GitHub's id once the entry has one`, async () => {
    await loadPrFiles({ id: `r1`, fullName: `acme/app`, installationId: 7, githubId: 77 }, 3)
    expect(h.resolve).toHaveBeenCalledWith(`acme/app`, { fallbackInstallationId: 7, sameInstallation: true, repositoryId: 77 })
  })

  it(`another installation's repository under that name is read without a token`, async () => {
    h.resolve.mockResolvedValueOnce(null)
    const answer = await loadPrFiles({ id: `r1`, fullName: `acme/app`, installationId: 7 }, 3)
    expect(h.fetchPullFiles).toHaveBeenCalledWith(`acme/app`, 3, null)
    expect(answer.files[0]!.filename).toBe(`acme/app:anon`)
  })

  it(`one entry's answer is never another's`, async () => {
    await loadPrFiles({ id: `r1`, fullName: `acme/app`, installationId: 7 }, 3)
    await loadPrFiles({ id: `r1`, fullName: `acme/app`, installationId: 7 }, 3)
    expect(h.fetchPullFiles).toHaveBeenCalledTimes(1)
    await loadPrFiles({ id: `r2`, fullName: `acme/app`, installationId: 8 }, 3)
    await loadPrFiles({ id: `r1`, fullName: `acme/app`, installationId: 8 }, 3)
    expect(h.fetchPullFiles).toHaveBeenCalledTimes(3)
  })

  it(`no pull request, no read`, async () => {
    expect(await loadPrFiles({ id: `r1`, fullName: `acme/app`, installationId: 7 }, null)).toEqual({ repo: null, prNumber: null, files: [] })
    expect(h.resolve).not.toHaveBeenCalled()
  })
})
