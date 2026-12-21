import { beforeEach, describe, expect, it, vi } from "vitest"
import { createHmac } from "node:crypto"

// EXP-1291: the webhook's pull_request handling resolves the PR to its
// `pull_requests` row by url and hands each transition to the pr-sync
// writers (mocked wholesale here: this file tests the routing, the claims
// and the actor resolution; the writers own their idempotent claims).

const h = vi.hoisted(() => {
  const selectQueue: unknown[][] = []
  // Writes are recorded with the drizzle table object they targeted so the
  // installation-lifecycle tests can assert WHICH table was written.
  const inserts: Array<{
    table: unknown
    values?: unknown
    conflictSet?: unknown
  }> = []
  const updates: Array<{
    table: unknown
    set: Record<string, unknown>
    where?: unknown
  }> = []
  const deletes: Array<{ table: unknown }> = []

  function selectChain(): Promise<unknown[]> & Record<string, () => unknown> {
    const p = Promise.resolve(
      selectQueue.shift() ?? []
    ) as Promise<unknown[]> & Record<string, () => unknown>
    for (const m of [`from`, `where`, `innerJoin`, `limit`]) {
      p[m] = () => p
    }
    return p
  }

  const select = vi.fn(() => selectChain())
  const insert = vi.fn((table: unknown) => {
    const record: { table: unknown; values?: unknown; conflictSet?: unknown } =
      { table }
    inserts.push(record)
    const chain = {
      values: (v: unknown) => {
        record.values = v
        return chain
      },
      onConflictDoUpdate: (arg: { set?: unknown }) => {
        record.conflictSet = arg?.set
        return Promise.resolve()
      },
      onConflictDoNothing: () => Promise.resolve(),
    }
    return chain
  })
  const update = vi.fn((table: unknown) => ({
    set: (set: Record<string, unknown>) => ({
      where: (where?: unknown) => {
        updates.push({ table, set, where })
        return Promise.resolve()
      },
    }),
  }))
  const del = vi.fn((table: unknown) => ({
    where: () => {
      deletes.push({ table })
      return Promise.resolve()
    },
  }))
  return {
    selectQueue,
    inserts,
    updates,
    deletes,
    select,
    fakeDb: { select, insert, update, delete: del },
  }
})

vi.mock(`@/db/connection`, () => ({ db: h.fakeDb }))
vi.mock(`@/lib/integrations/pr-sync`, () => ({
  adoptOutOfBandPullRequest: vi.fn(async () => {}),
  applyPullRequestBase: vi.fn(async () => ({ txid: 1 })),
  applyPullRequestClosed: vi.fn(async () => ({ applied: true, txid: 1 })),
  applyPullRequestDraft: vi.fn(async (): Promise<{ rootSessionId: string | null } | null> => null),
  applyPullRequestMerged: vi.fn(async () => ({ applied: true, txid: 1 })),
  applyPullRequestReopened: vi.fn(async () => {}),
  loadPullRequestByUrl: vi.fn(async (): Promise<{ id: string; repositoryId: string } | null> => null),
}))
vi.mock(`@/lib/merge-train/worker`, () => ({
  mergeTrainEdge: vi.fn(),
  onPullRequestPush: vi.fn(async () => null),
}))
vi.mock(`@/lib/merge-train/commit-checks`, async (importOriginal) => {
  const real = await importOriginal<typeof import("@/lib/merge-train/commit-checks")>()
  return { isTrainBranch: real.isTrainBranch, linkedTrainId: vi.fn(async () => `t-1`), writeCommitCheck: vi.fn(async () => 1) }
})
// EXP-1610: the check writers own their tests (pr-checks.test.ts); here only
// the routing of the CI events.
vi.mock(`@/lib/ci/mirror-checks`, () => ({
  isMirrorCheck: (name: string) => name.startsWith(`github `),
  writeMirrorCheck: vi.fn(async () => 1),
  hostedPullRequestsForMirror: vi.fn(async () => []),
}))
vi.mock(`@/lib/integrations/pr-checks`, async (importOriginal) => {
  const real = await importOriginal<typeof import("@/lib/integrations/pr-checks")>()
  return {
    checkFromGithubRun: real.checkFromGithubRun,
    pullRequestsForCheck: vi.fn(async () => [] as Array<{ id: string; repositoryId: string; base: string }>),
    recordGithubPullRequestHead: vi.fn(async () => [] as string[]),
    repairPullRequestChecks: vi.fn(async () => {}),
    requiredChecksFor: vi.fn(async () => new Set<string>([`gate`])),
    writePullRequestChecks: vi.fn(async () => null),
  }
})
vi.mock(`@/lib/integrations/github-app`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-app")>()),
  resolveRepoInstallationToken: vi.fn(async () => `tok`),
}))
// #EXP-1540: the attribution's own rules live in push-attribution.test.ts.
vi.mock(`@/lib/sessions/push-attribution`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/sessions/push-attribution")>()),
  attributePush: vi.fn(async () => null),
}))
vi.mock(`@/lib/integrations/github-deliveries`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-deliveries")>()),
  deliveredRepositories: vi.fn(async (): Promise<Array<{ id: string; teamId: string }>> => [{ id: `r1`, teamId: `t1` }]),
  deliveredMirrors: vi.fn(async () => [`hosted1`]),
}))
vi.mock(`@/lib/sessions/watchdog`, () => ({ touchSessionActivity: vi.fn(async () => {}) }))
// EXP-617: the resolver itself is covered in github-identity.test.ts — here
// we only assert WHICH actor the webhook hands it and that it reaches the
// writers.
vi.mock(`@/lib/integrations/github-identity`, () => ({
  resolveAppUserForGithubActor: vi.fn(async () => null),
}))

import * as prSync from "@/lib/integrations/pr-sync"
import { resolveAppUserForGithubActor } from "@/lib/integrations/github-identity"
import { repositories } from "@/db/schema"
import { mergeTrainEdge } from "@/lib/merge-train/worker"
import { deliveredRepositories } from "@/lib/integrations/github-deliveries"
import { attributePush } from "@/lib/sessions/push-attribution"
// Deliberately the REAL module (in-memory, no I/O): these tests exercise the
// claim → webhook handoff end to end.
import {
  _clearPrActorClaims,
  claimPrMerge,
  claimPrOpen,
} from "@/lib/integrations/pr-actor-claims"
import { Route } from "./github"

const prSyncMock = vi.mocked(prSync)

const SECRET = `test-webhook-secret`
const HTML_URL = `https://github.com/org/repo/pull/7`
const PR_ID = `55555555-5555-4555-8555-555555555555`
const MERGED_AT_ISO = `2026-07-11T10:00:00Z`

// The route file exports only the Route; its POST handler wraps
// handleGithubWebhook. Dig it out of the route options.
const postHandler = (
  Route.options as unknown as {
    server: {
      handlers: { POST: (ctx: { request: Request }) => Promise<Response> }
    }
  }
).server.handlers.POST

function sign(rawBody: string): string {
  return `sha256=${createHmac(`sha256`, SECRET).update(rawBody).digest(`hex`)}`
}

function webhookRequest(
  event: string,
  payload: unknown,
  opts?: { signature?: string }
): Request {
  const body = JSON.stringify(payload)
  return new Request(`http://localhost/api/webhooks/github`, {
    method: `POST`,
    headers: {
      "content-type": `application/json`,
      "x-github-event": event,
      "x-hub-signature-256": opts?.signature ?? sign(body),
    },
    body,
  })
}

function pullRequestPayload(overrides: {
  action: string
  merged?: boolean
  merged_at?: string | null
  base?: string
  draft?: boolean
  user?: unknown
  merged_by?: unknown
  sender?: unknown
  changes?: unknown
  updated_at?: string
}): unknown {
  return {
    action: overrides.action,
    pull_request: {
      html_url: HTML_URL,
      number: 7,
      title: `Fix the nav`,
      merged: overrides.merged ?? false,
      merged_at: overrides.merged_at ?? null,
      draft: overrides.draft ?? false,
      ...(overrides.updated_at ? { updated_at: overrides.updated_at } : {}),
      head: { ref: `exp/EXP-9` },
      ...(overrides.base ? { base: { ref: overrides.base } } : {}),
      user: overrides.user,
      merged_by: overrides.merged_by,
    },
    repository: { full_name: `org/repo` },
    sender: overrides.sender,
    ...(overrides.changes ? { changes: overrides.changes } : {}),
  }
}

const known = () => prSyncMock.loadPullRequestByUrl.mockResolvedValue({ id: PR_ID, repositoryId: `r1` } as never)

beforeEach(() => {
  process.env.GITHUB_WEBHOOK_SECRET = SECRET
  h.selectQueue.length = 0
  h.inserts.length = 0
  h.updates.length = 0
  h.deletes.length = 0
  _clearPrActorClaims()
  vi.clearAllMocks()
  prSyncMock.loadPullRequestByUrl.mockResolvedValue(null)
})

describe(`github webhook — pull_request routing (EXP-1291)`, () => {
  it(`closed+merged on a known PR → applyPullRequestMerged, unattributed without a claim`, async () => {
    known()
    const res = await postHandler({
      request: webhookRequest(
        `pull_request`,
        pullRequestPayload({ action: `closed`, merged: true, merged_at: MERGED_AT_ISO })
      ),
    })
    expect(res.status).toBe(200)
    expect(prSyncMock.applyPullRequestMerged).toHaveBeenCalledWith({
      pullRequestId: PR_ID,
      mergedAt: new Date(MERGED_AT_ISO),
      githubActorUserId: null,
      actorUserId: null,
    })
    expect(prSyncMock.adoptOutOfBandPullRequest).not.toHaveBeenCalled()
  })

  it(`closed+merged on an unknown PR adopts it first (a lost 'opened', REV-26)`, async () => {
    prSyncMock.loadPullRequestByUrl
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce({ id: PR_ID, repositoryId: `r1` } as never)
    await postHandler({
      request: webhookRequest(
        `pull_request`,
        pullRequestPayload({ action: `closed`, merged: true, merged_at: MERGED_AT_ISO, base: `master` })
      ),
    })
    expect(prSyncMock.adoptOutOfBandPullRequest).toHaveBeenCalledWith(
      expect.objectContaining({ url: HTML_URL, number: 7, head: `exp/EXP-9`, base: `master` })
    )
    expect(prSyncMock.applyPullRequestMerged).toHaveBeenCalledWith(
      expect.objectContaining({ pullRequestId: PR_ID })
    )
  })

  it(`an unknown merged PR nobody can adopt is acked with no write`, async () => {
    const res = await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `closed`, merged: true })),
    })
    expect(res.status).toBe(200)
    expect(prSyncMock.applyPullRequestMerged).not.toHaveBeenCalled()
  })

  it(`closed WITHOUT merging → applyPullRequestClosed`, async () => {
    known()
    await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `closed` })),
    })
    expect(prSyncMock.applyPullRequestClosed).toHaveBeenCalledWith({ pullRequestId: PR_ID })
    expect(prSyncMock.applyPullRequestMerged).not.toHaveBeenCalled()
  })

  it(`reopened forwards the live base and the draft flag`, async () => {
    known()
    await postHandler({
      request: webhookRequest(
        `pull_request`,
        pullRequestPayload({ action: `reopened`, base: `exp/EXP-8`, draft: true })
      ),
    })
    expect(prSyncMock.applyPullRequestReopened).toHaveBeenCalledWith({
      pullRequestId: PR_ID,
      base: `exp/EXP-8`,
      draft: true,
    })
  })

  it(`opened hands the PR to the out-of-band adoption`, async () => {
    await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `opened`, base: `master` })),
    })
    expect(prSyncMock.adoptOutOfBandPullRequest).toHaveBeenCalledWith({
      repositories: [{ id: `r1`, teamId: `t1` }],
      repoFullName: `org/repo`,
      url: HTML_URL,
      number: 7,
      title: `Fix the nav`,
      body: null,
      head: `exp/EXP-9`,
      base: `master`,
      draft: false,
      githubActorUserId: null,
      actorUserId: null,
    })
  })

  it(`opened consumes the open claim (keyed on the head branch)`, async () => {
    claimPrOpen(`org/repo`, `exp/EXP-9`, { userId: `user-1`, viaAgent: true })
    await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `opened`, base: `master` })),
    })
    expect(prSyncMock.adoptOutOfBandPullRequest).toHaveBeenCalledWith(
      expect.objectContaining({ actorUserId: `user-1`, actorViaAgent: true })
    )
  })

  it(`closed+merged consumes the merge claim exactly once`, async () => {
    known()
    claimPrMerge(`org/repo`, 7, { userId: `user-2`, viaAgent: false })
    const payload = pullRequestPayload({ action: `closed`, merged: true, merged_at: MERGED_AT_ISO })
    await postHandler({ request: webhookRequest(`pull_request`, payload) })
    expect(prSyncMock.applyPullRequestMerged).toHaveBeenLastCalledWith(
      expect.objectContaining({ actorUserId: `user-2`, actorViaAgent: false })
    )
    await postHandler({ request: webhookRequest(`pull_request`, payload) })
    expect(prSyncMock.applyPullRequestMerged).toHaveBeenLastCalledWith(
      expect.objectContaining({ actorUserId: null })
    )
  })

  it(`a merge claim never leaks into the opened path`, async () => {
    claimPrMerge(`org/repo`, 7, { userId: `user-2`, viaAgent: false })
    await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `opened`, base: `master` })),
    })
    expect(prSyncMock.adoptOutOfBandPullRequest).toHaveBeenCalledWith(
      expect.objectContaining({ actorUserId: null })
    )
  })

  it(`edited stores a BASE change and ignores other edits`, async () => {
    known()
    await postHandler({
      request: webhookRequest(
        `pull_request`,
        pullRequestPayload({ action: `edited`, base: `exp/EXP-10`, changes: { base: { from: { ref: `master` } } } })
      ),
    })
    expect(prSyncMock.applyPullRequestBase).toHaveBeenCalledWith({
      pullRequestId: PR_ID,
      base: `exp/EXP-10`,
    })
    vi.clearAllMocks()
    known()
    await postHandler({
      request: webhookRequest(
        `pull_request`,
        pullRequestPayload({ action: `edited`, base: `exp/EXP-10`, changes: { title: { from: `old` } } })
      ),
    })
    expect(prSyncMock.applyPullRequestBase).not.toHaveBeenCalled()
  })

  it.each([
    [`converted_to_draft`, true],
    [`ready_for_review`, false],
  ])(`%s flips the stored draft state`, async (action, draft) => {
    known()
    await postHandler({ request: webhookRequest(`pull_request`, pullRequestPayload({ action })) })
    expect(prSyncMock.applyPullRequestDraft).toHaveBeenCalledWith({ pullRequestId: PR_ID, draft })
  })

  // EXP-1418: every delivery carries GitHub's draft flag; the row follows it.
  it.each([
    [`synchronize`, true],
    [`edited`, false],
    [`opened`, true],
  ])(`%s syncs the stored draft state from pull_request.draft`, async (action, draft) => {
    known()
    await postHandler({ request: webhookRequest(`pull_request`, pullRequestPayload({ action, draft })) })
    expect(prSyncMock.applyPullRequestDraft).toHaveBeenCalledWith({ pullRequestId: PR_ID, draft })
  })

  it(`a generic delivery's draft flag carries its updated_at as the guard; an explicit flip records it`, async () => {
    known()
    const at = `2026-10-28T09:00:00Z`
    await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `synchronize`, draft: true, updated_at: at })),
    })
    expect(prSyncMock.applyPullRequestDraft).toHaveBeenLastCalledWith({ pullRequestId: PR_ID, draft: true, notBefore: new Date(at) })
    await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `ready_for_review`, updated_at: at })),
    })
    expect(prSyncMock.applyPullRequestDraft).toHaveBeenLastCalledWith({
      pullRequestId: PR_ID,
      draft: false,
      providerUpdatedAt: new Date(at),
    })
  })

  it(`a reopen records the delivery's updated_at as the applied PR state's time`, async () => {
    known()
    const at = `2026-10-28T10:00:00Z`
    await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `reopened`, draft: true, updated_at: at })),
    })
    expect(prSyncMock.applyPullRequestReopened).toHaveBeenCalledWith(
      expect.objectContaining({ pullRequestId: PR_ID, draft: true, providerUpdatedAt: new Date(at) })
    )
  })

  it(`a draft readied on GitHub is a merge-train edge for its PR; no flip, no edge`, async () => {
    known()
    vi.mocked(mergeTrainEdge).mockClear()
    prSyncMock.applyPullRequestDraft.mockResolvedValueOnce({ rootSessionId: `root-1` })
    await postHandler({ request: webhookRequest(`pull_request`, pullRequestPayload({ action: `ready_for_review` })) })
    expect(vi.mocked(mergeTrainEdge)).toHaveBeenCalledWith({ pullRequestId: PR_ID })
    vi.mocked(mergeTrainEdge).mockClear()
    prSyncMock.applyPullRequestDraft.mockResolvedValueOnce(null)
    await postHandler({ request: webhookRequest(`pull_request`, pullRequestPayload({ action: `ready_for_review` })) })
    expect(vi.mocked(mergeTrainEdge)).not.toHaveBeenCalled()
  })

  it(`rejects a bad signature with 401 before touching anything`, async () => {
    const res = await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `closed`, merged: true }), {
        signature: `sha256=bad`,
      }),
    })
    expect(res.status).toBe(401)
    expect(prSyncMock.loadPullRequestByUrl).not.toHaveBeenCalled()
  })
})

// EXP-617: GitHub tells us who acted; the mapping turns that into an app
// user so they can be kept out of a notification about their own click.
describe(`github webhook — GitHub actor identity (EXP-617)`, () => {
  const resolve = vi.mocked(resolveAppUserForGithubActor)
  const HUMAN = { id: 4242, login: `niach`, type: `User` }
  const BOT = { id: 1, login: `exponential[bot]`, type: `Bot` }

  it(`prefers merged_by over sender and forwards the resolved user`, async () => {
    known()
    resolve.mockResolvedValueOnce(`user-human`)
    await postHandler({
      request: webhookRequest(
        `pull_request`,
        pullRequestPayload({ action: `closed`, merged: true, merged_by: HUMAN, sender: BOT })
      ),
    })
    expect(resolve).toHaveBeenCalledWith(HUMAN)
    expect(prSyncMock.applyPullRequestMerged).toHaveBeenCalledWith(
      expect.objectContaining({ githubActorUserId: `user-human` })
    )
  })

  it(`falls back to sender when merged_by is absent`, async () => {
    known()
    await postHandler({
      request: webhookRequest(`pull_request`, pullRequestPayload({ action: `closed`, merged: true, sender: HUMAN })),
    })
    expect(resolve).toHaveBeenCalledWith(HUMAN)
  })

  it(`opened resolves the PR author`, async () => {
    resolve.mockResolvedValueOnce(`user-author`)
    await postHandler({
      request: webhookRequest(
        `pull_request`,
        pullRequestPayload({ action: `opened`, base: `master`, user: HUMAN, sender: BOT })
      ),
    })
    expect(resolve).toHaveBeenCalledWith(HUMAN)
    expect(prSyncMock.adoptOutOfBandPullRequest).toHaveBeenCalledWith(
      expect.objectContaining({ githubActorUserId: `user-author` })
    )
  })
})

// SLOP-24: installations are never stored (discovery lists them LIVE off the
// member's token). The lifecycle events only flag bound repos: `suspend`
// (reversible, REV2-29) and `deleted` (terminal) both stop token minting;
// `created`/`unsuspend` write nothing (a verified access proof clears flags).
describe(`github webhook — installation lifecycle (suspend/unsuspend/deleted)`, () => {
  const INSTALLATION_ID = 424242

  function installationPayload(action: string): unknown {
    return {
      action,
      installation: {
        id: INSTALLATION_ID,
        account: { login: `acme`, type: `Organization` },
      },
    }
  }

  const repositoryUpdates = () =>
    h.updates.filter((u) => u.table === repositories)

  it.each([`suspend`, `deleted`])(
    `%s flags the bound repos as inaccessible and stores nothing`,
    async (action) => {
      const res = await postHandler({
        request: webhookRequest(`installation`, installationPayload(action)),
      })

      expect(res.status).toBe(200)
      expect(h.updates).toHaveLength(1)
      expect(repositoryUpdates()).toHaveLength(1)
      expect(repositoryUpdates()[0].set.inaccessibleAt).toBeInstanceOf(Date)
      expect(h.inserts).toHaveLength(0)
      expect(h.deletes).toHaveLength(0)
    }
  )

  it.each([`created`, `unsuspend`])(`%s writes nothing`, async (action) => {
    const res = await postHandler({
      request: webhookRequest(`installation`, installationPayload(action)),
    })

    expect(res.status).toBe(200)
    expect(h.inserts).toHaveLength(0)
    expect(h.updates).toHaveLength(0)
    expect(h.deletes).toHaveLength(0)
  })

  it(`ignores an installation event with no installation id`, async () => {
    const res = await postHandler({
      request: webhookRequest(`installation`, { action: `suspend` }),
    })

    expect(res.status).toBe(200)
    expect(h.updates).toHaveLength(0)
    expect(h.deletes).toHaveLength(0)
  })
})

// EXP-363 hardening: the `repositories_added` heal used to match rows by
// full_name ALONE, so any installation of the App could rebind another team's
// registry row (clear its no-access flag + repoint installation_id) just by
// adding a same-named repo — reachable from outside via a renamed-then-
// squatted account. The heal's where clause must also scope by installation:
// the same installation, or a still-unbound row (SLOP-7: the claim subquery
// went with the claim tables).
describe(`github webhook — installation_repositories heal scoping`, () => {
  const INSTALLATION_ID = 515151

  function repoSelectionPayload(overrides: {
    added?: string[]
    removed?: string[]
  }): unknown {
    return {
      action: `added`,
      installation: {
        id: INSTALLATION_ID,
        account: { login: `acme`, type: `Organization` },
      },
      repositories_added: (overrides.added ?? []).map((full_name) => ({
        full_name,
      })),
      repositories_removed: (overrides.removed ?? []).map((full_name) => ({
        full_name,
      })),
    }
  }

  const repositoryUpdates = () =>
    h.updates.filter((u) => u.table === repositories)

  it(`removed flags rows scoped to THIS installation`, async () => {
    const res = await postHandler({
      request: webhookRequest(
        `installation_repositories`,
        repoSelectionPayload({ removed: [`acme/app`] })
      ),
    })

    expect(res.status).toBe(200)
    expect(repositoryUpdates()).toHaveLength(1)
    expect(repositoryUpdates()[0].set.inaccessibleAt).toBeInstanceOf(Date)
  })

  it(`added heals with the installation-scoped where clause, not by full_name alone`, async () => {
    const res = await postHandler({
      request: webhookRequest(
        `installation_repositories`,
        repoSelectionPayload({ added: [`acme/app`] })
      ),
    })

    expect(res.status).toBe(200)
    expect(repositoryUpdates()).toHaveLength(1)
    expect(repositoryUpdates()[0].set).toMatchObject({ inaccessibleAt: null })
    // #EXP-1614: the installation lands in provider_config.
    expect(repositoryUpdates()[0].set.providerConfig).toBeDefined()
    expect(repositoryUpdates()[0].where).toBeDefined()
  })

  it(`added writes each repo's visibility (#FEED-322)`, async () => {
    const res = await postHandler({
      request: webhookRequest(`installation_repositories`, {
        action: `added`,
        installation: { id: INSTALLATION_ID },
        repositories_added: [
          { full_name: `acme/secret`, private: true },
          { full_name: `acme/open`, private: false },
        ],
      }),
    })

    expect(res.status).toBe(200)
    const visibility = repositoryUpdates().filter((u) => `private` in u.set)
    expect(visibility.map((u) => u.set.private)).toEqual([true, false])
  })
})

// #FEED-322: a repo's own changes on GitHub reach its rows.
describe(`github webhook — repository events (FEED-322)`, () => {
  const INSTALLATION_ID = 616161
  const repositoryUpdates = () =>
    h.updates.filter((u) => u.table === repositories)

  function repositoryPayload(action: string, extra: Record<string, unknown> = {}): unknown {
    return {
      action,
      installation: { id: INSTALLATION_ID },
      repository: {
        name: `genui-bench`,
        full_name: `Niach/genui-bench`,
        private: action !== `publicized`,
        owner: { login: `Niach` },
      },
      ...extra,
    }
  }

  it.each([
    [`privatized`, true],
    [`publicized`, false],
    [`edited`, true],
  ])(`%s writes private = %s`, async (action, expected) => {
    const res = await postHandler({
      request: webhookRequest(`repository`, repositoryPayload(action)),
    })

    expect(res.status).toBe(200)
    expect(repositoryUpdates()).toHaveLength(1)
    expect(repositoryUpdates()[0].set).toEqual({ private: expected })
    expect(repositoryUpdates()[0].where).toBeDefined()
  })

  it(`renamed moves the full name off the old one`, async () => {
    const res = await postHandler({
      request: webhookRequest(
        `repository`,
        repositoryPayload(`renamed`, { changes: { repository: { name: { from: `bench` } } } })
      ),
    })

    expect(res.status).toBe(200)
    expect(repositoryUpdates()).toHaveLength(1)
    expect(repositoryUpdates()[0].set).toMatchObject({ fullName: `Niach/genui-bench` })
  })

  it(`transferred rebuilds the old name from the previous owner`, async () => {
    const res = await postHandler({
      request: webhookRequest(
        `repository`,
        repositoryPayload(`transferred`, { changes: { owner: { from: { user: { login: `old` } } } } })
      ),
    })

    expect(res.status).toBe(200)
    expect(repositoryUpdates()).toHaveLength(1)
    expect(repositoryUpdates()[0].set.fullName).toBe(`Niach/genui-bench`)
  })

  it.each([`deleted`, `archived`])(`%s writes nothing`, async (action) => {
    await postHandler({ request: webhookRequest(`repository`, repositoryPayload(action)) })
    expect(h.updates).toHaveLength(0)
  })

  it(`ignores an event with no installation`, async () => {
    await postHandler({
      request: webhookRequest(`repository`, { action: `privatized`, repository: { full_name: `a/b`, private: true } }),
    })
    expect(h.updates).toHaveLength(0)
  })
})


describe(`github webhook — CI events (EXP-1610)`, () => {
  it(`check_run upserts the run on every tracked PR it names, with the base's required checks`, async () => {
    const checks = await import(`@/lib/integrations/pr-checks`)
    vi.mocked(checks.pullRequestsForCheck).mockResolvedValue([{ id: PR_ID, number: 7, repositoryId: `r1`, base: `master` }])
    const res = await postHandler({
      request: webhookRequest(`check_run`, {
        action: `completed`,
        check_run: {
          name: `gate`,
          status: `completed`,
          conclusion: `failure`,
          head_sha: `abc123`,
          started_at: `2026-11-01T10:00:00Z`,
          completed_at: `2026-11-01T10:04:00Z`,
          details_url: `https://github.com/org/repo/actions/runs/1/job/2`,
          pull_requests: [{ number: 7, head: { sha: `abc123` } }],
          check_suite: { head_branch: `exp/EXP-9` },
        },
        repository: { full_name: `org/repo` },
        installation: { id: 5 },
      }),
    })
    expect(res.status).toBe(200)
    expect(checks.pullRequestsForCheck).toHaveBeenCalledWith({ repositoryIds: [`r1`], numbers: [7], headBranch: `exp/EXP-9` })
    expect(checks.writePullRequestChecks).toHaveBeenCalledWith(
      expect.objectContaining({
        pullRequestId: PR_ID,
        headSha: `abc123`,
        // #FEED-199: GitHub's current head of the PR, so a superseded run drops.
        prHeadSha: `abc123`,
        required: new Set([`gate`]),
        checks: [
          expect.objectContaining({
            name: `gate`,
            status: `completed`,
            conclusion: `failure`,
            detailsUrl: `https://github.com/org/repo/actions/runs/1/job/2`,
          }),
        ],
      })
    )
  })

  it(`a completed check_suite or workflow_run repairs its PRs; any other action is acked`, async () => {
    const checks = await import(`@/lib/integrations/pr-checks`)
    vi.mocked(checks.pullRequestsForCheck).mockResolvedValue([{ id: PR_ID, number: 7, repositoryId: `r1`, base: `master` }])
    for (const event of [`check_suite`, `workflow_run`]) {
      await postHandler({
        request: webhookRequest(event, {
          action: `completed`,
          [event]: { head_branch: `exp/EXP-9`, pull_requests: [{ number: 7 }] },
          repository: { full_name: `org/repo` },
        }),
      })
    }
    expect(checks.repairPullRequestChecks).toHaveBeenCalledTimes(2)
    vi.mocked(checks.repairPullRequestChecks).mockClear()
    await postHandler({
      request: webhookRequest(`workflow_run`, {
        action: `requested`,
        workflow_run: { head_branch: `exp/EXP-9`, pull_requests: [] },
        repository: { full_name: `org/repo` },
      }),
    })
    expect(checks.repairPullRequestChecks).not.toHaveBeenCalled()
  })

  it(`#FEED-315: a workflow_run attaches by branch only when a PR started it`, async () => {
    const checks = await import(`@/lib/integrations/pr-checks`)
    vi.mocked(checks.pullRequestsForCheck).mockClear()
    const run = (event: string) =>
      postHandler({
        request: webhookRequest(`workflow_run`, {
          action: `completed`,
          workflow_run: { event, head_branch: `exp/EXP-9`, head_sha: `old1`, pull_requests: [] },
          repository: { full_name: `org/repo` },
        }),
      })
    await run(`workflow_dispatch`)
    expect(checks.pullRequestsForCheck).toHaveBeenLastCalledWith({ repositoryIds: [`r1`], numbers: [], headBranch: null })
    await run(`pull_request`)
    expect(checks.pullRequestsForCheck).toHaveBeenLastCalledWith({ repositoryIds: [`r1`], numbers: [], headBranch: `exp/EXP-9` })
  })
})

describe(`github webhook — merge train commit checks (EXP-1709)`, () => {
  it(`a check_run on a train ref is kept per commit, never as a PR check; a hosted repository's train reads its own`, async () => {
    const checks = await import(`@/lib/integrations/pr-checks`)
    const commit = await import(`@/lib/merge-train/commit-checks`)
    vi.mocked(checks.writePullRequestChecks).mockClear()
    vi.mocked(checks.pullRequestsForCheck).mockClear()
    const res = await postHandler({
      request: webhookRequest(`check_run`, {
        action: `completed`,
        check_run: {
          name: `gate`,
          status: `completed`,
          conclusion: `success`,
          head_sha: `train1`,
          pull_requests: [],
          check_suite: { head_branch: `exp-train/t-1` },
        },
        repository: { full_name: `org/repo` },
      }),
    })
    expect(res.status).toBe(200)
    expect(commit.writeCommitCheck).toHaveBeenCalledWith({
      repositoryIds: [`r1`],
      sha: `train1`,
      check: expect.objectContaining({ name: `gate`, status: `completed`, conclusion: `success` }),
    })
    expect(checks.pullRequestsForCheck).not.toHaveBeenCalled()
    expect(checks.writePullRequestChecks).not.toHaveBeenCalled()
    const worker = await import(`@/lib/merge-train/worker`)
    expect(worker.mergeTrainEdge).toHaveBeenCalledWith({ repositoryId: `r1` })
    expect(worker.mergeTrainEdge).toHaveBeenCalledWith({ repositoryId: `hosted1` })
  })

  it(`#EXP-2857: a mirror check of a hosted PR's branch is written there; any other check is not`, async () => {
    const mirror = await import(`@/lib/ci/mirror-checks`)
    vi.mocked(mirror.writeMirrorCheck).mockClear()
    const deliver = (name: string, branch: string) =>
      postHandler({
        request: webhookRequest(`check_run`, {
          action: `completed`,
          check_run: { name, status: `completed`, conclusion: `failure`, head_sha: `h1`, pull_requests: [], check_suite: { head_branch: branch } },
          repository: { full_name: `org/repo` },
          installation: { id: 42 },
        }),
      })
    await deliver(`release suite`, `exp/a`)
    await deliver(`github rust-compiles ede`, `exp-train/t-1`)
    expect(mirror.writeMirrorCheck).not.toHaveBeenCalled()
    await deliver(`github rust-compiles ede`, `exp/a`)
    expect(mirror.writeMirrorCheck).toHaveBeenCalledWith({
      delivery: { fullName: `org/repo`, installationId: 42 },
      sha: `h1`,
      branch: `exp/a`,
      check: expect.objectContaining({ name: `github rust-compiles ede`, conclusion: `failure` }),
    })
  })

  it(`a push to a PR is the merge train's push`, async () => {
    const worker = await import(`@/lib/merge-train/worker`)
    prSyncMock.loadPullRequestByUrl.mockResolvedValueOnce({ id: PR_ID, repositoryId: `r1` } as never)
    await postHandler({
      request: webhookRequest(`pull_request`, {
        action: `synchronize`,
        pull_request: { html_url: `https://github.com/org/repo/pull/7`, number: 7, head: { sha: `h2`, ref: `exp/a` }, base: { ref: `master` } },
        repository: { full_name: `org/repo` },
      }),
    })
    expect(worker.onPullRequestPush).toHaveBeenCalledWith(PR_ID)
    // #FEED-315: the PR's head is recorded before its checks are read.
    const checks = await import(`@/lib/integrations/pr-checks`)
    expect(checks.recordGithubPullRequestHead).toHaveBeenCalledWith({ repositoryIds: [`r1`], number: 7, headSha: `h2` })
  })

  it(`a commit status on a train ref is kept; on any other branch it is acked only`, async () => {
    const commit = await import(`@/lib/merge-train/commit-checks`)
    vi.mocked(commit.writeCommitCheck).mockClear()
    await postHandler({
      request: webhookRequest(`status`, {
        sha: `train2`,
        context: `ci/legacy`,
        state: `failure`,
        target_url: `https://ci.example/1`,
        branches: [{ name: `exp-train/t-2` }],
        repository: { full_name: `org/repo` },
      }),
    })
    expect(commit.writeCommitCheck).toHaveBeenCalledWith({
      repositoryIds: [`r1`],
      sha: `train2`,
      check: { name: `ci/legacy`, status: `completed`, conclusion: `failure`, detailsUrl: `https://ci.example/1` },
    })
    vi.mocked(commit.writeCommitCheck).mockClear()
    await postHandler({
      request: webhookRequest(`status`, {
        sha: `x`,
        context: `ci/legacy`,
        state: `pending`,
        branches: [{ name: `master` }],
        repository: { full_name: `org/repo` },
      }),
    })
    expect(commit.writeCommitCheck).not.toHaveBeenCalled()
  })
})

// #EXP-1540: a branch push is credited to its session; a deletion and a
// default-branch push credit nobody.
describe(`push`, () => {
  beforeEach(() => {
    process.env.GITHUB_WEBHOOK_SECRET = SECRET
    vi.mocked(attributePush).mockClear()
  })
  const push = (payload: Record<string, unknown>) =>
    postHandler({
      request: webhookRequest(`push`, {
        repository: { full_name: `org/repo`, default_branch: `master` },
        ...payload,
      }),
    })

  it(`credits a branch push to its session`, async () => {
    expect((await push({ ref: `refs/heads/exp/session-1` })).status).toBe(200)
    expect(vi.mocked(attributePush)).toHaveBeenCalledWith({
      repositoryIds: [`r1`],
      branch: `exp/session-1`,
      at: undefined,
    })
  })

  it(`scopes to the delivering installation and dates the push from its payload`, async () => {
    await push({
      ref: `refs/heads/exp/session-1`,
      installation: { id: 42 },
      head_commit: { timestamp: `2026-10-01T10:00:00+02:00` },
    })
    expect(vi.mocked(attributePush)).toHaveBeenCalledWith({
      repositoryIds: [`r1`],
      branch: `exp/session-1`,
      at: new Date(`2026-10-01T08:00:00Z`),
    })
    expect(vi.mocked(deliveredRepositories)).toHaveBeenCalledWith({ fullName: `org/repo`, installationId: 42 })
  })

  it(`ignores deletions, the default branch and tags`, async () => {
    await push({ ref: `refs/heads/exp/session-1`, deleted: true })
    await push({ ref: `refs/heads/master` })
    await push({ ref: `refs/tags/v1` })
    expect(vi.mocked(attributePush)).not.toHaveBeenCalled()
  })
})
