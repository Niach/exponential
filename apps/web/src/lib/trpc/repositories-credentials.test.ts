import { TRPCError } from "@trpc/server"
import { beforeEach, describe, expect, it, vi } from "vitest"

// #EXP-1614: `repositories.credentials` hands a device the repo's git remote
// and an HTTP basic credential for it (GitHub: the https remote,
// `x-access-token` and the installation token), so devices stop building
// GitHub URLs. `installationToken` stays as its one-release shim, its
// output unchanged (old desktop builds read exactly it).

const h = vi.hoisted(() => ({
  selectQueue: [] as unknown[][],
  writes: [] as Array<Record<string, unknown>>,
}))

function selectBuilder() {
  const rows = h.selectQueue.shift() ?? []
  const builder = {
    from: () => builder,
    innerJoin: () => builder,
    where: () => builder,
    limit: async () => rows,
  }
  return builder
}

vi.mock(`@/db/connection`, () => ({
  db: {
    select: () => selectBuilder(),
    update: () => ({
      set: (values: Record<string, unknown>) => ({
        where: async () => {
          h.writes.push(values)
        },
      }),
    }),
  },
}))
vi.mock(`@/lib/auth`, () => ({ auth: {} }))
const { ecodeCredentials, ecodeRepositoryIdForRemote } = vi.hoisted(() => ({
  ecodeCredentials: vi.fn(async () => ({
    token: `expg_test`,
    expiresAt: new Date(0),
    remoteUrl: `exp://team/app`,
    username: `exp`,
    fullName: `team/app`,
    defaultBranch: `main`,
  })),
  ecodeRepositoryIdForRemote: vi.fn(async () => `00000000-0000-4000-8000-000000000001`),
}))
vi.mock(`@/lib/ecode/repos`, () => ({ ecodeCredentials, ecodeRepositoryIdForRemote }))
vi.mock(`@/lib/team-membership`, () => ({
  assertTeamMember: vi.fn(async () => ({ role: `member` })),
  getIssueTeamContext: vi.fn(),
}))
vi.mock(`@/lib/trpc/integrations`, () => ({ resolveRepoForConnect: vi.fn() }))
vi.mock(`@/lib/integrations/github-app`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-app")>()),
  githubAppConfigured: () => true,
  resolveRepoInstallationTokenInfo: vi.fn(async () => ({
    token: `ghs_minted`,
    installationId: 77,
    expiresAt: Date.parse(`2026-11-13T05:00:00Z`),
  })),
  resolveRepoDefaultBranch: vi.fn(async () => ({ defaultBranch: `master`, private: false })),
  installationPermissions: vi.fn(async (): Promise<Record<string, `read` | `write`> | null> => ({
    contents: `write`,
    pull_requests: `write`,
    administration: `write`,
  })),
}))

import { db } from "@/db/connection"
import { installationPermissions, resolveRepoInstallationTokenInfo } from "@/lib/integrations/github-app"
import { repositoriesRouter } from "@/lib/trpc/repositories"

// The callers here have no sign-in row.
vi.mock(`@/lib/auth/sign-in-row`, async (original) => ({ ...(await original<object>()), assertCredentialStands: async () => {} }))

const REPO_ID = `22222222-2222-4222-8222-222222222222`
const row = (extra: Record<string, unknown> = {}) => ({
  id: REPO_ID,
  teamId: `t1`,
  provider: `github`,
  fullName: `acme/app`,
  remoteUrl: null,
  defaultBranch: `master`,
  defaultBranchOverride: null,
  installationId: 77,
  inaccessibleAt: null,
  sharedByUserId: null,
  archivedAt: null,
  ...extra,
})

const caller = repositoriesRouter.createCaller({
  session: { user: { id: `actor` } },
  db,
  request: new Request(`http://localhost/`),
} as never)

beforeEach(() => {
  h.selectQueue.length = 0
  h.writes.length = 0
})

describe(`repositories.credentials (#EXP-1614)`, () => {
  it(`GitHub: the https remote, x-access-token and the installation token`, async () => {
    h.selectQueue.push([row()])
    await expect(caller.credentials({ repositoryId: REPO_ID })).resolves.toEqual({
      remoteUrl: `https://github.com/acme/app.git`,
      username: `x-access-token`,
      token: `ghs_minted`,
      expiresAt: new Date(`2026-11-13T05:00:00Z`),
      fullName: `acme/app`,
      defaultBranch: `master`,
    })
  })

  it(`a row's own remote_url wins`, async () => {
    h.selectQueue.push([row({ remoteUrl: `https://git.example/acme/app.git` })])
    const out = await caller.credentials({ repositoryId: REPO_ID })
    expect(out.remoteUrl).toBe(`https://git.example/acme/app.git`)
  })

  it(`installationToken (the shim) keeps its exact output`, async () => {
    h.selectQueue.push([row()])
    await expect(caller.installationToken({ repositoryId: REPO_ID })).resolves.toEqual({
      token: `ghs_minted`,
      fullName: `acme/app`,
      defaultBranch: `master`,
      expiresAt: new Date(`2026-11-13T05:00:00Z`),
    })
  })

  it(`a legacy row learns its installation (provider_config)`, async () => {
    h.selectQueue.push([row({ installationId: null })])
    await caller.credentials({ repositoryId: REPO_ID })
    expect(h.writes[0]).toMatchObject({ inaccessibleAt: null })
    expect(h.writes[0]!.providerConfig).toBeDefined()
  })

  it(`an eCode repository gets its exp:// remote and a repo token (#EXP-1616)`, async () => {
    h.selectQueue.push([row({ provider: `ecode`, fullName: `team/app` })])
    const out = await caller.credentials({ repositoryId: REPO_ID })
    expect(ecodeCredentials).toHaveBeenCalledWith(expect.any(String), REPO_ID)
    expect(out).toMatchObject({ remoteUrl: `exp://team/app`, username: `exp`, token: `expg_test`, defaultBranch: `main` })
  })

  it(`git-remote-exp names the repo by its exp:// URL (#EXP-1616)`, async () => {
    h.selectQueue.push([row({ provider: `ecode`, fullName: `team/app` })])
    await caller.credentials({ remote: `exp://team/app` })
    expect(ecodeRepositoryIdForRemote).toHaveBeenCalledWith(`exp://team/app`)
    await expect(caller.credentials({} as never)).rejects.toThrow()
  })

  it(`the token carries the installation's rights without administration (#EXP-2863)`, async () => {
    h.selectQueue.push([row()])
    await caller.credentials({ repositoryId: REPO_ID })
    const opts = vi.mocked(resolveRepoInstallationTokenInfo).mock.calls.at(-1)![1] as {
      permissions: (installationId: number) => Promise<Record<string, string>>
    }
    await expect(opts.permissions(77)).resolves.toEqual({ contents: `write`, pull_requests: `write` })
    vi.mocked(installationPermissions).mockResolvedValueOnce(null)
    await expect(opts.permissions(77)).rejects.toThrow()
  })

  it(`an unknown or empty grant refuses, never a full token nor "no access" (#EXP-2863)`, async () => {
    const resolve = vi.mocked(resolveRepoInstallationTokenInfo)
    const viaGrant = (async (_repo: string, opts?: { permissions?: unknown }) => {
      await (opts!.permissions as (id: number) => Promise<unknown>)(77)
      return { token: `ghs_minted`, installationId: 77, expiresAt: 0 }
    }) as never
    resolve.mockImplementationOnce(viaGrant)
    vi.mocked(installationPermissions).mockResolvedValueOnce(null)
    h.selectQueue.push([row()])
    await expect(caller.credentials({ repositoryId: REPO_ID })).rejects.toMatchObject({ code: `INTERNAL_SERVER_ERROR` })
    resolve.mockImplementationOnce(viaGrant)
    vi.mocked(installationPermissions).mockResolvedValueOnce({ administration: `write` })
    h.selectQueue.push([row()])
    await expect(caller.credentials({ repositoryId: REPO_ID })).rejects.toMatchObject({ code: `PRECONDITION_FAILED` })
    expect(h.writes).toEqual([])
  })

  it(`a repository GitHub answers for under another name is refused; the first answer stores its id (#EXP-2863)`, async () => {
    const { resolveRepoDefaultBranch } = await import(`@/lib/integrations/github-app`)
    vi.mocked(resolveRepoDefaultBranch).mockResolvedValueOnce({ defaultBranch: `master`, private: false, fullName: `other/app`, githubId: 5 })
    h.selectQueue.push([row()])
    await expect(caller.credentials({ repositoryId: REPO_ID })).rejects.toMatchObject({ code: `PRECONDITION_FAILED`, message: `This repository was renamed or moved on GitHub. Reconnect it in team settings → Repositories.` })

    vi.mocked(resolveRepoDefaultBranch).mockResolvedValueOnce({ defaultBranch: `master`, private: false, fullName: `Acme/App`, githubId: 5 })
    h.selectQueue.push([row()])
    h.writes.length = 0
    await caller.credentials({ repositoryId: REPO_ID })
    expect(h.writes.some((w) => `providerConfig` in w)).toBe(true)

    vi.mocked(resolveRepoDefaultBranch).mockResolvedValueOnce({ defaultBranch: `master`, private: false, fullName: `acme/app`, githubId: 6 })
    h.selectQueue.push([row({ githubId: 5 })])
    await expect(caller.credentials({ repositoryId: REPO_ID })).rejects.toMatchObject({ message: expect.stringContaining(`renamed or moved on GitHub`) })
    const opts = vi.mocked(resolveRepoInstallationTokenInfo).mock.calls.at(-1)![1] as { repositoryId?: number }
    expect(opts.repositoryId).toBe(5)
  })

  it(`the lookup reads with the token just minted; no answer and no stored id = no token (#EXP-2863)`, async () => {
    const { resolveRepoDefaultBranch } = await import(`@/lib/integrations/github-app`)
    vi.mocked(resolveRepoDefaultBranch).mockClear()
    h.selectQueue.push([row()])
    const minted = await caller.credentials({ repositoryId: REPO_ID })
    expect(vi.mocked(resolveRepoDefaultBranch).mock.calls.at(-1)).toEqual([expect.any(String), { token: minted.token }])

    vi.mocked(resolveRepoDefaultBranch).mockResolvedValueOnce(null)
    h.selectQueue.push([row()])
    await expect(caller.credentials({ repositoryId: REPO_ID })).rejects.toMatchObject({ message: expect.stringContaining(`Try again`) })

    // With the id stored, the token itself is bound to it.
    vi.mocked(resolveRepoDefaultBranch).mockResolvedValueOnce(null)
    h.selectQueue.push([row({ githubId: 5 })])
    await expect(caller.credentials({ repositoryId: REPO_ID })).resolves.toMatchObject({ token: expect.any(String) })
  })
})

describe(`repositories.credentials by name`, () => {
  it(`answers a missing repository and somebody else's alike`, async () => {
    const remote = `exp://team/app`
    const answers: unknown[] = []
    ecodeRepositoryIdForRemote.mockRejectedValueOnce(new TRPCError({ code: `NOT_FOUND`, message: `missing` }))
    await caller.credentials({ remote }).catch((e: TRPCError) => answers.push([e.code, e.message]))
    h.selectQueue.push([row({ provider: `ecode` })])
    ecodeCredentials.mockRejectedValueOnce(new TRPCError({ code: `FORBIDDEN`, message: `not a member` }))
    await caller.credentials({ remote }).catch((e: TRPCError) => answers.push([e.code, e.message]))
    expect(answers).toEqual(Array(2).fill([`NOT_FOUND`, `${remote} is not a repository you can use`]))
  })
})
