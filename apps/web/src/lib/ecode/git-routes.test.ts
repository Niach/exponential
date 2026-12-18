import { beforeEach, describe, expect, it, vi } from "vitest"

// #EXP-1616: the wire of eCode's own git (`/api/ecode/git/<op>`): the repo
// token is the bearer, membership is re-checked per call, job-only ops stay
// job-only, uploads are scoped to the repo's prefix and sized by the bucket,
// and a push is ONE CAS (a moved ref = 409 + the ref).

const TEAM = `11111111-1111-4111-8111-111111111111`
const REPO = `22222222-2222-4222-8222-222222222222`
const SHA_A = `a`.repeat(40)
const SHA_B = `b`.repeat(40)

const h = vi.hoisted(() => ({
  repo: null as Record<string, unknown> | null,
  member: true,
  pushes: [] as unknown[],
  pushResult: { ok: true } as { ok: true } | { ok: false; rejected: string } | { ok: false; protected: true },
  jobRuns: true,
  jobAsked: [] as unknown[],
  bundles: [] as unknown[],
  restores: [] as unknown[],
  storageChecks: [] as number[],
  uploads: [] as unknown[],
  published: [] as unknown[],
  indexed: [] as string[],
  changed: [] as unknown[],
}))

vi.mock(`@/db/connection`, () => ({
  db: {
    select: () => ({ from: () => ({ where: () => ({ limit: async () => (h.repo ? [h.repo] : []) }) }) }),
  },
}))
vi.mock(`@/lib/auth/access`, () => ({
  resolveTeamAccess: async () => {
    if (!h.member) {
      const { TRPCError } = await import(`@trpc/server`)
      throw new TRPCError({ code: `FORBIDDEN`, message: `Not a member` })
    }
    return { kind: `member` }
  },
}))
vi.mock(`@/lib/ecode/git-store`, async (original) => ({
  ...(await original<typeof import("@/lib/ecode/git-store")>()),
  listRefs: async () => ({ "refs/exp-wip/topic": SHA_B, "refs/heads/main": SHA_A }),
  livePacks: async () => [{ id: `p1`, key: `k1`, bytes: 10, seq: 1 }],
  recordPush: async (args: unknown) => {
    h.pushes.push(args)
    return h.pushResult
  },
  recordUpload: async (args: unknown) => {
    h.uploads.push(args)
  },
  recordBundle: async (args: unknown) => {
    h.bundles.push(args)
  },
  replaceRepository: async (args: unknown) => {
    h.restores.push(args)
  },
}))
vi.mock(`@/lib/storage`, () => ({
  presignGet: async (key: string) => `https://bucket.test/${key}?sig=get`,
  presignPut: async (key: string) => `https://bucket.test/${key}?sig=put`,
  headObject: async () => ({ sizeBytes: 1234, contentType: null }),
}))
vi.mock(`@/lib/billing`, () => ({
  assertWithinStorageLimit: async (_team: string, bytes: number) => {
    h.storageChecks.push(bytes)
  },
}))
vi.mock(`@/lib/ecode/jobs`, () => ({
  jobRuns: async (job: unknown) => {
    h.jobAsked.push(job)
    return h.jobRuns
  },
  queueMaintenance: async () => null,
}))
vi.mock(`@/lib/ecode/code/object-store`, () => ({
  indexAfterPush: async (repositoryId: string) => void h.indexed.push(repositoryId),
}))
vi.mock(`@/lib/ecode/sync`, () => ({
  noteRefChangeLater: (repositoryId: string, refs: unknown) => void h.changed.push([repositoryId, refs]),
}))
vi.mock(`@/lib/ecode/ecode-host`, () => ({
  pgEcodeHost: {
    publish: async (_repo: unknown, events: unknown[]) => {
      h.published.push(...events)
    },
  },
}))

process.env.BETTER_AUTH_SECRET = `test-secret`
const { handleGitRequest } = await import(`@/lib/ecode/git-routes`)
const { mintRepoToken, verifyRepoToken } = await import(`@/lib/ecode/repo-token`)

const member = () => mintRepoToken({ repositoryId: REPO, userId: `u1` }).token
const COMMAND = `33333333-3333-4333-8333-333333333333`
const job = (op: string) => mintRepoToken({ repositoryId: REPO, userId: `u1`, scope: `job`, job: { commandId: COMMAND, op } }).token

function call(op: string, token: string | null, init: { method?: string; body?: unknown; query?: string } = {}) {
  return handleGitRequest(
    new Request(`https://app.test/api/ecode/git/${op}${init.query ?? ``}`, {
      method: init.method ?? (init.body ? `POST` : `GET`),
      headers: token ? { authorization: `Bearer ${token}`, "content-type": `application/json` } : {},
      ...(init.body ? { body: JSON.stringify(init.body) } : {}),
    }),
    op
  )
}

beforeEach(() => {
  h.repo = { id: REPO, teamId: TEAM, fullName: `team/app`, defaultBranch: `main`, override: null, provider: `ecode`, archivedAt: null }
  h.member = true
  h.jobRuns = true
  h.jobAsked = []
  h.pushes = []
  h.pushResult = { ok: true }
  h.bundles = []
  h.restores = []
  h.storageChecks = []
  h.uploads = []
  h.published = []
})

describe(`the repo token`, () => {
  it(`round-trips, expires and refuses a tampered or foreign token`, () => {
    const { token, expiresAt } = mintRepoToken({ repositoryId: REPO, userId: `u1`, now: 1_000 })
    expect(verifyRepoToken(token, 2_000)).toMatchObject({ r: REPO, u: `u1`, s: `member` })
    expect(verifyRepoToken(token, expiresAt.getTime())).toBeNull()
    expect(verifyRepoToken(token.slice(0, -2) + `xx`, 2_000)).toBeNull()
    expect(verifyRepoToken(`ghs_abc`, 2_000)).toBeNull()
    process.env.BETTER_AUTH_SECRET = `another`
    expect(verifyRepoToken(token, 2_000)).toBeNull()
    process.env.BETTER_AUTH_SECRET = `test-secret`
  })
})

describe(`/api/ecode/git (#EXP-1616)`, () => {
  it(`refuses a request without a valid token, a non-ecode repo and a removed member`, async () => {
    expect((await call(`refs`, null)).status).toBe(401)
    h.repo = { ...h.repo!, provider: `github` }
    expect((await call(`refs`, member())).status).toBe(404)
    h.repo = { ...h.repo!, provider: `ecode` }
    h.member = false
    expect((await call(`refs`, member())).status).toBe(403)
  })

  // #EXP-2393: snapshots are listed too: a resume or a move fetches them back.
  it(`lists the refs with the default branch as HEAD, and the packs as presigned GETs`, async () => {
    expect(await (await call(`refs`, member())).json()).toEqual({ head: `refs/heads/main`, refs: { "refs/exp-wip/topic": SHA_B, "refs/heads/main": SHA_A } })
    expect(await (await call(`packs`, member(), { query: `?after=0` })).json()).toEqual({
      packs: [{ id: `p1`, seq: 1, bytes: 10, url: `https://bucket.test/k1?sig=get` }],
    })
  })

  it(`hands out an upload under the repo's prefix after the storage check; bundles are job-only`, async () => {
    const res = await call(`upload`, member(), { body: { kind: `pack`, bytes: 99 } })
    const out = (await res.json()) as { key: string; url: string }
    expect(out.key).toMatch(new RegExp(`^ecode/${TEAM}/${REPO}/packs/[0-9a-f-]+\\.pack$`))
    expect(out.url).toContain(`sig=put`)
    expect(h.storageChecks).toEqual([99])
    // Counted from the grant on (the sweep deletes it if never committed).
    expect(h.uploads).toEqual([{ teamId: TEAM, repositoryId: REPO, key: out.key, bytes: 99 }])
    expect((await call(`upload`, member(), { body: { kind: `bundle`, bytes: 5 } })).status).toBe(403)
    expect((await call(`upload`, job(`backup`), { body: { kind: `bundle`, bytes: 5 } })).status).toBe(200)
  })

  it(`a push records the pack at the bucket's size and CASes its refs; a moved ref is 409`, async () => {
    const pack = `ecode/${TEAM}/${REPO}/packs/x.pack`
    const ok = await call(`push`, member(), { body: { pack, updates: [{ ref: `refs/heads/topic`, old: null, new: SHA_B }] } })
    expect(ok.status).toBe(200)
    expect(h.pushes[0]).toMatchObject({ repositoryId: REPO, pack: { key: pack, bytes: 1234 }, updates: [{ ref: `refs/heads/topic`, old: null, new: SHA_B }] })
    expect(h.published).toEqual([{ kind: `pushed`, branch: `topic`, sha: SHA_B }])
    // #EXP-2226: the pack index and repo_commits follow in the background.
    await vi.waitFor(() => expect(h.indexed).toEqual([REPO]))
    // A deleted branch goes on the bus, and every pushed ref to the mirror (#EXP-2176).
    await call(`push`, member(), { body: { updates: [{ ref: `refs/heads/topic`, old: SHA_B, new: null }] } })
    expect(h.published.at(-1)).toEqual({ kind: `branch_deleted`, branch: `topic` })
    expect(h.changed.at(-1)).toEqual([REPO, [`refs/heads/topic`]])
    h.pushResult = { ok: false, rejected: `refs/heads/main` }
    const moved = await call(`push`, member(), { body: { pack: null, updates: [{ ref: `refs/heads/main`, old: SHA_B, new: SHA_A }] } })
    expect(moved.status).toBe(409)
    expect(await moved.json()).toEqual({ ok: false, rejected: `refs/heads/main` })
  })

  it(`#EXP-2393: a member's push to refs/exp-wip/<branch> is stored and fetchable, and triggers nothing`, async () => {
    h.indexed = []
    h.changed = []
    const wip = `refs/exp-wip/exp/session-1`
    const pack = `ecode/${TEAM}/${REPO}/packs/w.pack`
    const ok = await call(`push`, member(), { body: { pack, updates: [{ ref: wip, old: null, new: SHA_B }] } })
    expect(ok.status).toBe(200)
    expect(h.pushes).toMatchObject([{ repositoryId: REPO, pack: { key: pack }, updates: [{ ref: wip, old: null, new: SHA_B }] }])
    // A forced re-snapshot is a CAS like any other; a raced one is 409.
    expect((await call(`push`, member(), { body: { updates: [{ ref: wip, old: SHA_B, new: SHA_A }] } })).status).toBe(200)
    // No push event (PR sync, CI, merge train), no mirror, no code index.
    await new Promise((resolve) => setTimeout(resolve, 10))
    expect(h.published).toEqual([])
    expect(h.changed).toEqual([])
    expect(h.indexed).toEqual([])
    // Alongside a branch, only the branch is announced.
    await call(`push`, member(), { body: { updates: [{ ref: `refs/heads/exp/session-1`, old: null, new: SHA_A }, { ref: wip, old: SHA_A, new: SHA_B }] } })
    expect(h.published).toEqual([{ kind: `pushed`, branch: `exp/session-1`, sha: SHA_A }])
    expect(h.changed).toEqual([[REPO, [`refs/heads/exp/session-1`]]])
    // A removed member's token pushes no snapshot either.
    h.member = false
    expect((await call(`push`, member(), { body: { updates: [{ ref: wip, old: SHA_B, new: SHA_A }] } })).status).toBe(403)
    // Other non-branch refs stay refused.
    h.member = true
    for (const ref of [`refs/notes/x`, `refs/exp-wipx/y`, `refs/pull/1/head`, `refs/exp-wip`]) {
      expect((await call(`push`, member(), { body: { updates: [{ ref, old: null, new: SHA_A }] } })).status).toBe(400)
    }
  })

  it(`refuses a foreign pack key, a bad ref, a non-branch ref and deleting the default branch`, async () => {
    const bad = async (body: unknown) => (await call(`push`, member(), { body })).status
    expect(await bad({ pack: `ecode/other/x/packs/a.pack`, updates: [] })).toBe(400)
    expect(await bad({ updates: [{ ref: `refs/heads/../x`, old: null, new: SHA_A }] })).toBe(400)
    expect(await bad({ updates: [{ ref: `refs/notes/x`, old: null, new: SHA_A }] })).toBe(400)
    expect(await bad({ updates: [{ ref: `refs/heads/main`, old: SHA_A, new: null }] })).toBe(403)
    expect(h.pushes).toEqual([])
  })

  it(`backup, restore and object reads are job-only`, async () => {
    const bundle = `ecode/${TEAM}/${REPO}/bundles/b.bundle`
    expect((await call(`bundle`, member(), { body: { key: bundle, refs: {} } })).status).toBe(403)
    expect((await call(`bundle`, job(`backup`), { body: { key: bundle, refs: { "refs/heads/main": SHA_A } } })).status).toBe(200)
    expect(h.bundles[0]).toMatchObject({ key: bundle, bytes: 1234, refs: { "refs/heads/main": SHA_A } })
    expect((await call(`object`, member(), { query: `?key=${bundle}` })).status).toBe(403)
    expect(await (await call(`object`, job(`restore`), { query: `?key=${bundle}` })).json()).toEqual({ url: `https://bucket.test/${bundle}?sig=get` })
    const pack = `ecode/${TEAM}/${REPO}/packs/r.pack`
    expect((await call(`restore`, member(), { body: { pack, refs: {} } })).status).toBe(403)
    expect((await call(`restore`, job(`restore`), { body: { pack, refs: { "refs/heads/main": SHA_A } } })).status).toBe(200)
    expect(h.restores[0]).toMatchObject({ pack: { key: pack, bytes: 1234 }, refs: { "refs/heads/main": SHA_A } })
    // #EXP-2176: a restore moves every ref; the mirror follows.
    expect(h.changed.at(-1)).toEqual([REPO, `all`])
  })

  it(`#EXP-2860: a push the store refuses as protected is 403 with the pull request text, and announces nothing`, async () => {
    const { PROTECTED_BRANCH_MESSAGE } = await import(`@/lib/ecode/protected-branch`)
    h.pushResult = { ok: false, protected: true }
    h.changed = []
    const res = await call(`push`, member(), { body: { updates: [{ ref: `refs/heads/main`, old: SHA_A, new: SHA_B }] } })
    expect(res.status).toBe(403)
    expect(await res.json()).toEqual({ error: PROTECTED_BRANCH_MESSAGE })
    expect(PROTECTED_BRANCH_MESSAGE).toMatch(/open a pull request/)
    expect(h.pushes).toMatchObject([{ importJob: undefined }])
    expect(h.published).toEqual([])
    expect(h.changed).toEqual([])
  })

  it(`#EXP-2860: a job's token is good for its own op, only while the job runs`, async () => {
    const pack = `ecode/${TEAM}/${REPO}/packs/j.pack`
    const bundle = `ecode/${TEAM}/${REPO}/bundles/j.bundle`
    const updates = [{ ref: `refs/heads/main`, old: SHA_A, new: SHA_B }]
    // Any job reads and sends objects; only an import's moves refs by push.
    for (const op of [`squash`, `merge`, `compose`, `rebase_onto`, `backup`, `repack`, `restore`, `mirror`, `push_train`]) {
      expect((await call(`refs`, job(op))).status).toBe(200)
      expect((await call(`push`, job(op), { body: { pack, updates: [] } })).status).toBe(200)
      expect((await call(`push`, job(op), { body: { pack, updates } })).status).toBe(403)
    }
    h.pushes = []
    expect((await call(`push`, job(`import`), { body: { pack, updates } })).status).toBe(200)
    expect(h.pushes).toMatchObject([{ updates, importJob: { op: `import` } }])
    // Each maintenance route takes its own job's token alone.
    expect((await call(`restore`, job(`backup`), { body: { pack, refs: {} } })).status).toBe(403)
    expect((await call(`bundle`, job(`restore`), { body: { key: bundle, refs: {} } })).status).toBe(403)
    expect((await call(`repack`, job(`restore`), { body: { pack, replaces: [] } })).status).toBe(403)
    expect((await call(`object`, job(`squash`), { query: `?key=${bundle}` })).status).toBe(403)
    expect(h.restores).toEqual([])
    // It names its command, repository and owner; over = refused everywhere.
    expect(h.jobAsked.at(-1)).toEqual({ commandId: COMMAND, op: `squash`, repositoryId: REPO, userId: `u1` })
    h.jobRuns = false
    h.pushes = []
    expect((await call(`refs`, job(`import`))).status).toBe(401)
    expect((await call(`push`, job(`import`), { body: { pack, updates } })).status).toBe(401)
    expect((await call(`restore`, job(`restore`), { body: { pack, refs: {} } })).status).toBe(401)
    // A job token that names no job is none.
    h.jobRuns = true
    const unnamed = mintRepoToken({ repositoryId: REPO, userId: `u1`, scope: `job` }).token
    expect((await call(`restore`, unnamed, { body: { pack, refs: {} } })).status).toBe(401)
    expect(h.pushes).toEqual([])
  })

  it(`#EXP-2860: other spellings of a branch are no refs a push may name`, async () => {
    for (const ref of [`HEAD`, `main`, `heads/main`, `refs/heads//main`, `refs/heads/./main`, `refs/heads/main/`, `refs/heads/main.lock`, `refs/remotes/origin/main`, `refs/replace/${SHA_A}`, `refs/notes/main`]) {
      expect((await call(`push`, member(), { body: { updates: [{ ref, old: null, new: SHA_B }] } })).status, ref).toBe(400)
    }
    expect(h.pushes).toEqual([])
  })
})
