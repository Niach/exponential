// #FEED-380: the runner-token mint retries once with a fresh installation
// token: a cached one predates an accepted Administration: write and kept
// the registration failing for up to an hour.
import { beforeEach, describe, expect, it, vi } from "vitest"

const gh = vi.hoisted(() => ({
  resolve: vi.fn(async () => `inst-token`),
  forget: vi.fn(),
  fetch: vi.fn(),
}))

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/integrations/github-app`, () => ({
  resolveRepoInstallationToken: gh.resolve,
  forgetRepoInstallationTokens: gh.forget,
  githubApiHeaders: (token: string) => ({ authorization: `token ${token}` }),
}))
vi.mock(`@/lib/integrations/github-client`, () => ({ githubFetch: gh.fetch }))
vi.mock(`@/lib/integrations/github-error`, () => ({ githubErrorMessage: async () => `nope` }))

const { appTokenSource } = await import(`@/lib/ci/actions-runners`)

const reply = (status: number, body: unknown = {}) => ({ ok: status < 300, status, json: async () => body })

describe(`appTokenSource`, () => {
  beforeEach(() => {
    gh.forget.mockClear()
    gh.fetch.mockReset()
  })

  it(`re-mints the installation token once after a 403 and succeeds`, async () => {
    gh.fetch.mockResolvedValueOnce(reply(403)).mockResolvedValueOnce(reply(201, { token: `RT`, expires_at: `2099-01-01T00:00:00Z` }))
    const token = await appTokenSource.mint({ fullName: `acme/app`, installationId: 7 }, `registration`)
    expect(token).toEqual({ token: `RT`, expiresAt: `2099-01-01T00:00:00Z` })
    expect(gh.forget).toHaveBeenCalledWith(`acme/app`)
    expect(gh.fetch).toHaveBeenCalledTimes(2)
  })

  it(`still says what permission is missing when the fresh token is refused too`, async () => {
    gh.fetch.mockResolvedValue(reply(403))
    await expect(appTokenSource.mint({ fullName: `acme/app`, installationId: 7 }, `registration`)).rejects.toThrow(/Administration: write/)
    expect(gh.fetch).toHaveBeenCalledTimes(2)
  })

  it(`does not re-mint on success`, async () => {
    gh.fetch.mockResolvedValueOnce(reply(201, { token: `RT` }))
    await appTokenSource.mint({ fullName: `acme/app`, installationId: 7 }, `remove`)
    expect(gh.forget).not.toHaveBeenCalled()
  })
})
