import { beforeEach, describe, expect, it, vi } from "vitest"
import type { CiJob, PullRequest } from "@/db/schema"

// #FEED-407 (emcp pr-get.json): a failing check our own CI wrote answers
// its job's log excerpt (read from our log store, only for one of this PR's
// jobs at its head sha, named by a URL on this server); a GitHub Actions
// check still reads GitHub.

const mocks = vi.hoisted(() => ({
  ownCiJobOfPullRequest: vi.fn(),
  readLogTail: vi.fn(),
  loadRepository: vi.fn(),
  resolveGatedRepoToken: vi.fn(),
  githubFetch: vi.fn(),
}))
vi.mock(`@/lib/ci/own-checks`, () => ({ ownCiJobOfPullRequest: mocks.ownCiJobOfPullRequest }))
vi.mock(`@/lib/ci/logs`, () => ({ readLogTail: mocks.readLogTail }))
vi.mock(`@/lib/trpc/repositories`, () => ({ loadRepository: mocks.loadRepository, resolveGatedRepoToken: mocks.resolveGatedRepoToken }))
vi.mock(`@/lib/integrations/github-client`, () => ({ githubFetch: mocks.githubFetch }))
vi.mock(`@/lib/integrations/github-app`, () => ({ githubApiHeaders: () => ({}) }))
vi.mock(`@/lib/notification-email-policy`, () => ({ appBaseUrl: () => `https://app.exponential.at` }))
vi.mock(`@/lib/ci/github-runs`, () => ({ githubLogText: (text: string) => text }))

const { pullRequestFailingLogs } = await import(`@/lib/integrations/github-pr-logs`)

const REPO = `adde4378-9b2f-4dec-9f05-859a18370c71`
const RUN = `7056b38f-051e-44c0-a331-d4a5e62bdf22`
const JOB = `5a16287a-4a75-4e84-9015-101cc436ca95`
const pr = { id: `p`, repositoryId: REPO, headSha: `f1305fe69b82` } as PullRequest
const ownUrl = `https://app.exponential.at/t/exponential/ci/${RUN}?job=${JOB}`
const job = { id: JOB } as CiJob

beforeEach(() => {
  vi.clearAllMocks()
  mocks.loadRepository.mockResolvedValue({ id: REPO, provider: `ecode`, fullName: `exponential/exponential` })
})

describe(`pullRequestFailingLogs`, () => {
  it(`an own-CI check answers its job's log excerpt`, async () => {
    mocks.ownCiJobOfPullRequest.mockResolvedValue(job)
    mocks.readLogTail.mockResolvedValue(`test a ... ok\nthread 'x' panicked at src/lib.rs:3:9:\nboom\n`)
    const logs = await pullRequestFailingLogs(pr, [{ name: `ecode desktop-touched`, url: ownUrl, required: false }])
    expect(logs).toEqual([{ name: `ecode desktop-touched`, url: ownUrl, required: false, excerpt: `test a ... ok\nthread 'x' panicked at src/lib.rs:3:9:\nboom` }])
    // Scoped to this PR (repository, pull request, head sha); only the tail is read.
    expect(mocks.ownCiJobOfPullRequest).toHaveBeenCalledWith(pr, JOB)
    expect(mocks.readLogTail).toHaveBeenCalledWith(job, 262144)
  })

  it(`a URL naming a job that is not this PR's reads nothing`, async () => {
    mocks.ownCiJobOfPullRequest.mockResolvedValue(null)
    const [log] = await pullRequestFailingLogs(pr, [{ name: `ecode gate`, url: ownUrl, required: true }])
    expect(log).toMatchObject({ excerpt: null, note: expect.stringContaining(`not one of this pull request's`) })
    expect(mocks.readLogTail).not.toHaveBeenCalled()
  })

  it(`a run-page URL on another host is not ours`, async () => {
    const url = `https://evil.example/t/exponential/ci/${RUN}?job=${JOB}`
    const [log] = await pullRequestFailingLogs(pr, [{ name: `ecode gate`, url, required: true }])
    expect(log).toMatchObject({ excerpt: null })
    expect(mocks.ownCiJobOfPullRequest).not.toHaveBeenCalled()
  })

  it(`an unreadable log answers a fixed note, never the storage error`, async () => {
    mocks.ownCiJobOfPullRequest.mockResolvedValue(job)
    mocks.readLogTail.mockRejectedValue(new Error(`NoSuchKey: ci-logs/team/job/000003 at http://garage:3900/internal`))
    const [log] = await pullRequestFailingLogs(pr, [{ name: `ecode gate`, url: ownUrl, required: true }])
    expect(log).toMatchObject({ excerpt: null, note: `The log could not be read: open its url.` })
  })

  it(`a GitHub Actions check still reads GitHub's job log`, async () => {
    mocks.loadRepository.mockResolvedValue({ id: REPO, provider: `github`, fullName: `Niach/exponential` })
    mocks.resolveGatedRepoToken.mockResolvedValue(`tok`)
    mocks.githubFetch.mockResolvedValue(new Response(`##[error]boom`, { status: 200 }))
    const url = `https://github.com/Niach/exponential/actions/runs/1/job/2`
    const [log] = await pullRequestFailingLogs(pr, [{ name: `gate`, url, required: true }])
    expect(log).toMatchObject({ excerpt: `##[error]boom` })
    expect(mocks.githubFetch).toHaveBeenCalledWith(`/repos/Niach/exponential/actions/jobs/2/logs`, expect.anything())
    expect(mocks.ownCiJobOfPullRequest).not.toHaveBeenCalled()
  })
})
