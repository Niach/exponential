// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { and, eq, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { deviceCommands, devices, events, repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb, retryingConflict } from "@/test/real-db"

// #EXP-2863: an import without a credential is of a public repository; a
// connected GitHub repository or a deploy token needs no such check.

const remote = vi.hoisted(() => ({
  asked: [] as string[],
  answer: async (_url: string): Promise<`public` | `closed` | `unreachable`> => `public`,
}))
vi.mock(`@/lib/ecode/public-remote`, () => ({
  remoteReach: async (url: string) => {
    remote.asked.push(url)
    return remote.answer(url)
  },
}))
vi.mock(`@/lib/steer`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/steer")>()),
  relayPostNudge: async () => ({ delivered: false }),
}))
vi.mock(`@/lib/integrations/github-app`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-app")>()),
  installationPermissions: async () => ({ contents: `write`, metadata: `read` }),
  resolveRepoInstallationTokenInfo: async (fullName: string) => (fullName === `acme/covered` ? { token: `ghs_installation`, installationId: 7 } : null),
}))

const ready = await probeRealDb(`SELECT to_regclass('public.repo_refs') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[ecode sync-import.real-db] skipped: ${ready.reason}`)
const sync = await import(`@/lib/ecode/sync`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
const list = (ids: string[]) => sql.raw(`('${ids.join(`','`)}')`)
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${list(made.teams)}`))
  if (made.users.length) await retryingConflict(() => db.execute(sql`DELETE FROM users WHERE id IN ${list(made.users)}`))
})
beforeEach(() => {
  remote.asked.length = 0
  remote.answer = async () => `public`
})

async function world() {
  const owner = `imp-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@import.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const slug = `imp-${id8()}`
  const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
  await db.insert(devices).values({
    userId: owner,
    deviceId: `dev-${id8()}`,
    label: `box`,
    kind: `server`,
    caps: [`ecode-jobs`],
    runner: { enabled: true, labels: [], slots: 1, timeoutMin: 30 },
    runnerTeamIds: [team!.id],
    lastSeenAt: new Date(),
  })
  const [repo] = await db
    .insert(repositories)
    .values({ teamId: team!.id, provider: `ecode`, fullName: `${slug}/app`, remoteUrl: `exp://${slug}/app`, defaultBranch: `main`, private: true })
    .returning({ id: repositories.id })
  const repositoryId = repo!.id
  return {
    teamId: team!.id,
    repositoryId,
    start: (url: string, token?: string) => sync.setRepositorySync(owner, { repositoryId, mode: `import`, url, ...(token ? { token } : {}) }),
    stop: () => sync.setRepositorySync(owner, { repositoryId, mode: `none` }),
    connect: (installationId: number) =>
      db.insert(repositories).values({ teamId: team!.id, provider: `github`, fullName: `acme/covered`, defaultBranch: `main`, providerConfig: { installationId } }),
    jobs: async () =>
      (
        await db
          .select({ payload: deviceCommands.payload })
          .from(deviceCommands)
          .where(and(eq(deviceCommands.status, `pending`), sql`${deviceCommands.payload}->>'repositoryId' = ${repositoryId}`))
      ).map((row) => JSON.parse(String(row.payload.args)) as Record<string, unknown>),
    state: async () => (await db.select({ sync: repositories.sync }).from(repositories).where(eq(repositories.id, repositoryId)))[0]!.sync,
    failures: async () =>
      (await db.select({ id: events.id }).from(events).where(and(eq(events.teamId, team!.id), eq(events.name, sync.SYNC_FAILED_EVENT)))).length,
  }
}

describe.skipIf(!ready.ok)(`#EXP-2863: an import without a credential`, () => {
  const ELSEWHERE = `https://git.example.com/acme/app`
  const GITHUB = `https://github.com/acme/covered`

  it(`runs for a public repository, on GitHub or another host`, async () => {
    for (const url of [ELSEWHERE, GITHUB]) {
      const w = await world()
      await w.start(url)
      expect(await w.jobs()).toEqual([{ op: `import`, url }])
      expect((await w.state()).lastError).toBeNull()
    }
    expect(remote.asked).toEqual([ELSEWHERE, GITHUB])
  })

  it(`does not start for another one, and the status says what helps`, async () => {
    remote.answer = async () => `closed`
    const w = await world()
    expect(await w.start(ELSEWHERE)).toMatchObject({ mode: `import`, lastError: sync.SYNC_NOT_PUBLIC_MESSAGE })
    expect(await w.jobs()).toEqual([])
    expect((await w.state()).lastError).toBe(sync.SYNC_NOT_PUBLIC_MESSAGE)
    expect(await w.failures()).toBe(1)
    await w.start(GITHUB)
    expect((await w.state()).lastError).toBe(sync.SYNC_NOT_PUBLIC_GITHUB_MESSAGE)
    // Connected through an installation GitHub no longer names.
    await w.connect(8)
    await w.start(GITHUB)
    expect((await w.state()).lastError).toBe(sync.SYNC_NO_ACCESS_MESSAGE)
    remote.answer = async () => `unreachable`
    await w.start(ELSEWHERE)
    expect((await w.state()).lastError).toBe(sync.SYNC_UNREACHABLE_MESSAGE)
    await w.start(GITHUB)
    expect((await w.state()).lastError).toBe(sync.SYNC_UNREACHABLE_GITHUB_MESSAGE)
    expect(await w.jobs()).toEqual([])
    // It answers again: the next try runs.
    remote.answer = async () => `public`
    await w.start(ELSEWHERE)
    expect(await w.jobs()).toHaveLength(1)
    expect((await w.state()).lastError).toBeNull()
  })

  it(`a deploy token or the team's connection is a credential: nothing is asked`, async () => {
    remote.answer = async () => `closed`
    const w = await world()
    await w.start(ELSEWHERE, `deploy`)
    expect(await w.jobs()).toEqual([{ op: `import`, url: ELSEWHERE, username: `x-access-token`, token: `deploy` }])
    const connected = await world()
    await connected.connect(7)
    await connected.start(GITHUB)
    expect(await connected.jobs()).toMatchObject([{ op: `import`, token: `ghs_installation` }])
    expect(remote.asked).toEqual([])
  })

  it(`settings changed while the remote answers win`, async () => {
    for (const reach of [`public`, `closed`] as const) {
      const w = await world()
      remote.answer = async () => {
        await w.stop()
        return reach
      }
      await w.start(ELSEWHERE)
      expect(await w.jobs()).toEqual([])
      expect(await w.state()).toMatchObject({ mode: `none`, lastError: null })
    }
  })

  it(`a default branch protected while the remote answers stops it`, async () => {
    const w = await world()
    remote.answer = async () => {
      const ciConfig = { protectedDefaultBranch: true, protectedSince: new Date().toISOString() }
      await db.update(repositories).set({ ciConfig }).where(eq(repositories.id, w.repositoryId))
      return `public`
    }
    await w.start(ELSEWHERE)
    expect(await w.jobs()).toEqual([])
    expect((await w.state()).lastError).toBe(sync.SYNC_PROTECTED_MESSAGE)
    // Protected before: the owner's import runs.
    remote.answer = async () => `public`
    await w.start(ELSEWHERE)
    expect(await w.jobs()).toHaveLength(1)
  })
})
