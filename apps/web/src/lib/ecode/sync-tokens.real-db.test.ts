// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb, retryingConflict } from "@/test/real-db"

// #EXP-2863: a sync's GitHub token carries only the rights of its purpose
// (a device's push or read: a token narrowed to those rights; the server's
// calls: the connection's token).

const gh = vi.hoisted(() => ({
  minted: [] as Array<{ fullName: string; opts: unknown; token: string }>,
  installationId: 7,
  n: 0,
}))
vi.mock(`@/lib/ecode/public-remote`, () => ({ remoteReach: async () => `public` }))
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

type Scope = { permissions?: (installationId: number) => Promise<Record<string, string>> } | undefined

describe.skipIf(!ready.ok)(`#EXP-2863: sync token rights`, () => {
  it(`a mirror job gets a push token, an import a read token, the server the connection's`, async () => {
    const w = await world()
    const repo = { id: w.repoId, teamId: w.teamId, syncTokenCiphertext: null }
    const mirror = await sync.syncJob(`mirror`, repo, `https://github.com/acme/covered`)
    expect(mirror).toMatchObject({ op: `mirror`, url: `https://github.com/acme/covered.git`, username: `x-access-token`, token: `ghs_1` })
    const pushScope = gh.minted[0]!.opts as Scope
    // Narrowed to the grant: no administration, no actions.
    expect(await pushScope!.permissions!(7)).toEqual({ contents: `write`, metadata: `read` })

    const imported = await sync.syncJob(`import`, repo, `https://github.com/acme/covered`)
    expect(imported).toMatchObject({ op: `import`, token: `ghs_2` })
    const readScope = gh.minted[1]!.opts as Scope
    expect(await readScope!.permissions!(7)).toEqual({ contents: `read`, metadata: `read` })

    const server = await sync.syncCredentials(repo, `https://github.com/acme/covered`, `server`)
    expect(server.token).toBe(`ghs_3`)
    expect(gh.minted[2]!.opts).toBeUndefined()
  })

  it(`a connection with GitHub's id binds every sync token to it, not to the name (#EXP-2863)`, async () => {
    // bob/secrets moved to org/foo while org/secrets exists: the entry's id
    // (org/foo's) is what the token names, never whatever answers to the name.
    const w = await world()
    await db.execute(sql`UPDATE repositories SET provider_config = provider_config || '{"githubId": 77}'::jsonb WHERE team_id = ${w.teamId} AND provider = 'github'`)
    const repo = { id: w.repoId, teamId: w.teamId, syncTokenCiphertext: null }
    await sync.syncCredentials(repo, `https://github.com/acme/covered`, `push`)
    expect(gh.minted.at(-1)!.opts).toMatchObject({ repositoryId: 77 })
    await sync.syncCredentials(repo, `https://github.com/acme/covered`, `server`)
    expect(gh.minted.at(-1)!.opts).toEqual({ repositoryId: 77 })
    // Two connections of the name that disagree on the id: no token.
    await db.insert(repositories).values({ teamId: w.teamId, provider: `github`, fullName: `Acme/Covered`, defaultBranch: `main`, private: true, providerConfig: { installationId: 7, githubId: 78 } })
    const minted = gh.minted.length
    expect((await sync.syncCredentials(repo, `https://github.com/acme/covered`, `push`)).token).toBeUndefined()
    expect(gh.minted.length).toBe(minted)
  })

  it(`a token from another installation is not handed out`, async () => {
    const w = await world()
    gh.installationId = 99
    const credentials = await sync.syncCredentials({ id: w.repoId, teamId: w.teamId, syncTokenCiphertext: null }, `https://github.com/acme/covered`, `push`)
    expect(credentials.token).toBeUndefined()
    expect(gh.minted).toHaveLength(1)
  })
})

describe.skipIf(!ready.ok)(`#EXP-2863: a sync's deploy token and a mirror without credentials`, () => {
  const sealedOf = async (repoId: string) =>
    String(((await db.execute(sql`SELECT coalesce(sync_token_ciphertext, '') AS t FROM repositories WHERE id = ${repoId}`)).rows[0] as { t: string }).t)

  it(`the stored deploy token stays with its remote: another host or path drops it`, async () => {
    const w = await world({ mirror: null })
    await sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url: `https://git.example.com/acme/app`, token: `bob:s3cret` })
    expect(await sealedOf(w.repoId)).not.toBe(``)
    // Same remote (another spelling): kept.
    await sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url: `https://GIT.example.com/acme/app` })
    expect(await sealedOf(w.repoId)).not.toBe(``)
    // Another port: dropped.
    await expect(sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url: `https://git.example.com:8443/acme/app` })).rejects.toMatchObject({
      message: sync.SYNC_NEEDS_TOKEN_MESSAGE,
    })
    // The path in another case: dropped.
    await expect(sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url: `https://git.example.com/acme/App` })).rejects.toMatchObject({
      message: sync.SYNC_NEEDS_TOKEN_MESSAGE,
    })
    // Plain http is no sync URL at all.
    await expect(sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url: `http://git.example.com/acme/app` })).rejects.toMatchObject({
      code: `BAD_REQUEST`,
    })
    expect(await sealedOf(w.repoId)).not.toBe(``)
    // Another path: dropped, so a mirror there is refused without a new one.
    await expect(sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url: `https://git.example.com/acme/other` })).rejects.toMatchObject({
      message: sync.SYNC_NEEDS_TOKEN_MESSAGE,
    })
    await sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `none`, url: `https://git.example.org/acme/app` })
    expect(await sealedOf(w.repoId)).toBe(``)
  })

  it(`a mirror to another host needs a deploy token; an import does not`, async () => {
    const w = await world({ mirror: null })
    await expect(sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `mirror`, url: `https://git.example.com/acme/app` })).rejects.toMatchObject({
      message: sync.SYNC_NEEDS_TOKEN_MESSAGE,
    })
    const { createEcodeRepository } = await import(`@/lib/ecode/repos`)
    await expect(createEcodeRepository(w.owner, { teamId: w.teamId, name: `m-${id8()}`, mirrorUrl: `https://git.example.com/acme/app` })).rejects.toMatchObject({
      message: sync.SYNC_NEEDS_TOKEN_MESSAGE,
    })
    await expect(sync.setRepositorySync(w.owner, { repositoryId: w.repoId, mode: `import`, url: `https://git.example.com/acme/app` })).resolves.toMatchObject({ mode: `import` })
  })
})
