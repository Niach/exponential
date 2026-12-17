// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { devices, repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb, retryingConflict } from "@/test/real-db"

// #EXP-2863: a sync's GitHub token carries only the rights of its purpose
// (a device's push or read: its own token, ended once the job answers; the
// server's calls: the connection's token).

const gh = vi.hoisted(() => ({
  minted: [] as Array<{ fullName: string; opts: unknown; token: string }>,
  revoked: [] as string[],
  installationId: 7,
  n: 0,
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
}))
vi.mock(`@/lib/trpc/devices`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/trpc/devices")>()),
  awaitDeviceCommand: async () => null,
  nudgeDevice: () => {},
}))
vi.mock(`@/lib/integrations/github-app`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-app")>()),
  installationPermissions: async () => ({ contents: `write`, metadata: `read`, administration: `write`, actions: `write` }),
  resolveRepoInstallationTokenInfo: async (fullName: string, opts?: unknown) => {
    if (fullName.toLowerCase() !== `acme/covered`) return null
    gh.n += 1
    const token = `ghs_${gh.n}`
    gh.minted.push({ fullName, opts, token })
    return { token, installationId: gh.installationId, expiresAt: Date.now() + 3600_000 }
  },
  revokeInstallationToken: async (token: string) => {
    gh.revoked.push(token)
    return true
  },
}))

const ready = await probeRealDb(`
  SELECT (EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'repositories' AND column_name = 'sync_token_ciphertext')
    AND to_regclass('public.repo_refs') IS NOT NULL) AS ok
`)
if (!ready.ok) console.info(`[ecode sync-tokens.real-db] skipped: ${ready.reason}`)

const sync = await import(`@/lib/ecode/sync`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${sql.raw(`('${made.teams.join(`','`)}')`)}`))
  if (made.users.length) await retryingConflict(() => db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`))
})
beforeEach(() => {
  gh.minted.length = 0
  gh.revoked.length = 0
  gh.installationId = 7
})

async function world(opts: { mirror?: string | null; mode?: `mirror` | `import`; archived?: boolean } = {}) {
  const owner = `syt-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@sync.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const slug = `syt-${id8()}`
  const [team] = await db.insert(teams).values({ name: `Sync`, slug }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
  const url = opts.mirror === null ? null : (opts.mirror ?? `https://github.com/acme/covered`)
  const [repo] = await db
    .insert(repositories)
    .values({
      teamId: team!.id,
      provider: `ecode`,
      fullName: `${slug}/app`,
      remoteUrl: `exp://${slug}/app`,
      defaultBranch: `main`,
      private: true,
      ...(url ? { sync: { mode: opts.mode ?? `mirror`, url } } : {}),
      ...(opts.archived ? { archivedAt: new Date() } : {}),
    })
    .returning({ id: repositories.id, fullName: repositories.fullName })
  await db.insert(repositories).values({ teamId: team!.id, provider: `github`, fullName: `acme/covered`, defaultBranch: `main`, private: true, providerConfig: { installationId: 7 } })
  return { owner, teamId: team!.id, repoId: repo!.id, hosted: repo!.fullName }
}

type Scope = { fresh?: boolean; permissions?: (installationId: number) => Promise<Record<string, string>> } | undefined

describe.skipIf(!ready.ok)(`#EXP-2863: sync token rights`, () => {
  it(`a mirror job gets its own push token, an import its own read token, the server the connection's`, async () => {
    const w = await world()
    const repo = { id: w.repoId, teamId: w.teamId, syncTokenCiphertext: null }
    const mirror = await sync.syncJob(`mirror`, repo, `https://github.com/acme/covered`)
    expect(mirror).toMatchObject({ op: `mirror`, url: `https://github.com/acme/covered.git`, username: `x-access-token`, token: `ghs_1` })
    const pushScope = gh.minted[0]!.opts as Scope
    expect(pushScope?.fresh).toBe(true)
    // Narrowed to the grant: no administration, no actions.
    expect(await pushScope!.permissions!(7)).toEqual({ contents: `write`, metadata: `read` })

    const imported = await sync.syncJob(`import`, repo, `https://github.com/acme/covered`)
    expect(imported).toMatchObject({ op: `import`, token: `ghs_2` })
    const readScope = gh.minted[1]!.opts as Scope
    expect(readScope?.fresh).toBe(true)
    expect(await readScope!.permissions!(7)).toEqual({ contents: `read`, metadata: `read` })

    const server = await sync.syncCredentials(repo, `https://github.com/acme/covered`, `server`)
    expect(server.token).toBe(`ghs_3`)
    expect(gh.minted[2]!.opts).toBeUndefined()
  })

  it(`a job token from another installation is ended at once and not handed out`, async () => {
    const w = await world()
    gh.installationId = 99
    const credentials = await sync.syncCredentials({ id: w.repoId, teamId: w.teamId, syncTokenCiphertext: null }, `https://github.com/acme/covered`, `push`)
    expect(credentials.token).toBeUndefined()
    expect(gh.revoked).toEqual([gh.minted[0]!.token])
  })

  it(`a job the device never answers ends its token too`, async () => {
    const w = await world()
    await db.insert(devices).values({
      userId: w.owner,
      deviceId: `dev-${id8()}`,
      label: `box`,
      kind: `server`,
      caps: [`ecode-jobs`],
      runner: { enabled: true, labels: [], slots: 1, timeoutMin: 30 },
      lastSeenAt: new Date(),
    })
    const { runJob } = await import(`@/lib/ecode/jobs`)
    const job = { op: `push_train` as const, url: `https://github.com/acme/covered.git`, username: `x-access-token`, token: `ghs_unanswered`, branch: `exp-train/t1`, sha: `38a7a3cc6f355b432c849d83a60cde1554aef526` }
    await expect(runJob({ id: w.repoId, fullName: w.hosted, provider: `ecode`, teamId: w.teamId }, job)).rejects.toThrow(/did not answer/)
    await vi.waitFor(() => expect(gh.revoked).toContain(`ghs_unanswered`))
  })

  it(`the answer of a job ends its token`, async () => {
    const w = await world()
    const payload = { repositoryId: w.repoId, op: `mirror`, args: JSON.stringify({ op: `mirror`, url: `https://github.com/acme/covered.git`, username: `x-access-token`, token: `ghs_job` }) }
    await sync.recordSyncOutcome({ id: crypto.randomUUID(), kind: `ecode_job`, status: `done`, result: JSON.stringify({ ok: true, result: {} }), payload, createdAt: new Date() })
    await vi.waitFor(() => expect(gh.revoked).toContain(`ghs_job`))
  })
})
