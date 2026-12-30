// @vitest-environment node
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest"
import { sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, issues, repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb, retryingConflict } from "@/test/real-db"

// #EXP-2863: an issue's branch comparison is read from GitHub for a connected
// GitHub repository only, with the token of the installation it was
// connected through.

const asked: string[] = []
const compared: Array<{ repo: string; token: string | null }> = []
vi.mock(`@/lib/integrations/github-app`, async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/integrations/github-app")>()),
  githubAppConfigured: () => true,
  resolveRepoInstallationTokenInfo: async (fullName: string) => {
    asked.push(fullName)
    return { token: `ghs_7`, installationId: 7, expiresAt: 0 }
  },
  peekBranchDiff: (_scope: string, repo: string) => {
    asked.push(repo)
    return null
  },
  fetchBranchDiff: async ({ repo, token }: { repo: string; token: string | null }) => {
    compared.push({ repo, token })
    return { repo, prNumber: null, files: [] }
  },
}))

const ready = await probeRealDb(`SELECT to_regclass('public.repositories') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[branch-diff.real-db] skipped: ${ready.reason}`)
const { repositoriesRouter } = await import(`@/lib/trpc/repositories`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
const list = (ids: string[]) => sql.raw(`('${ids.join(`','`)}')`)
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await retryingConflict(() => db.execute(sql`DELETE FROM teams WHERE id IN ${list(made.teams)}`))
  if (made.users.length) await retryingConflict(() => db.execute(sql`DELETE FROM users WHERE id IN ${list(made.users)}`))
})
beforeEach(() => {
  asked.length = 0
  compared.length = 0
})

async function branchDiff(repo: Partial<typeof repositories.$inferInsert>) {
  const owner = `bd-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${owner}, 'Tester', ${`${owner}@bd.test`}, true, false, now(), now())
  `)
  made.users.push(owner)
  const slug = `bd-${id8()}`
  const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
  const fullName = `${slug}/app`
  const [row] = await db.insert(repositories).values({ teamId: team!.id, fullName, defaultBranch: `main`, ...repo }).returning({ id: repositories.id })
  const [board] = await db.insert(boards).values({ teamId: team!.id, name: `Core`, slug: `core-${id8()}`, prefix: `BD`, repositoryId: row!.id }).returning({ id: boards.id })
  const [issue] = await db
    .insert(issues)
    .values({ teamId: team!.id, boardId: board!.id, title: `T`, creatorId: owner } as typeof issues.$inferInsert)
    .returning({ id: issues.id })
  const caller = repositoriesRouter.createCaller({ session: { user: { id: owner }, session: { id: `s` } }, db, request: new Request(`http://localhost/`) } as never)
  return { fullName, result: await caller.branchDiff({ issueId: issue!.id }) }
}

describe.skipIf(!ready.ok)(`#EXP-2863: repositories.branchDiff`, () => {
  it(`a connected GitHub repository is compared with its installation's token`, async () => {
    const { fullName, result } = await branchDiff({ provider: `github`, providerConfig: { installationId: 7 } })
    expect(result).toMatchObject({ repo: fullName })
    expect(compared).toEqual([{ repo: fullName, token: `ghs_7` }])
  })

  it(`a hosted repository has no comparison on GitHub: nothing is asked for`, async () => {
    const { result } = await branchDiff({ provider: `ecode` })
    expect(result).toBeNull()
    expect(asked).toEqual([])
    expect(compared).toEqual([])
  })

  it(`a name under another installation gets no token`, async () => {
    const { fullName } = await branchDiff({ provider: `github`, providerConfig: { installationId: 8 } })
    expect(compared).toEqual([{ repo: fullName, token: null }])
  })
})
