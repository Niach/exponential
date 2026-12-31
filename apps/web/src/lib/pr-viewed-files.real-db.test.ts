// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { pullRequests, pullRequestViewedFiles, repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2975 against the REAL migrated Postgres: private marks, a new commit,
// the other reader, and nothing on the PR moves.

const ready = await probeRealDb(`SELECT to_regclass('public.pull_request_viewed_files') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[pr-viewed-files.real-db] skipped: ${ready.reason}`)

const { reviewPullRequestFiles, setPullRequestFileViewed } = await import(`@/lib/pull-requests`)
const { partialForgeForTests, setForgeForTests } = await import(`@/lib/ecode/forge`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `viewed-test-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@viewed.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

afterAll(async () => {
  setForgeForTests(null)
  if (!ready.ok) return
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  for (const id of made.users) await db.execute(sql`DELETE FROM users WHERE id = ${id}`)
})

const patch = (text: string) => ({ additions: 1, deletions: 1, patch: `@@ -1 +1 @@\n-old\n+${text}` })
/** The PR's newest commit, at which its changes are read. */
const at = (headSha: string) => ({
  readPullRequest: async () => ({
    number: 1,
    state: `open` as const,
    merged: false,
    draft: false,
    headSha,
    headRef: `feature`,
    baseRef: `main`,
    title: ``,
    mergedAt: null,
    mergedBy: null,
    author: null,
  }),
})
const push = (headSha: string, a: string, b: string) =>
  setForgeForTests(() =>
    partialForgeForTests({
      kind: `github`,
      ...at(headSha),
      files: async () =>
        [
          { path: `a.ts`, ...patch(a) },
          { path: `b.ts`, ...patch(b) },
        ].map((file) => ({ previousPath: null, change: `modified` as const, headSha, ...file })),
    })
  )

describe.skipIf(!ready.ok)(`viewed files`, () => {
  it(`GitHub's full page may miss files, our own forge lists them all`, async () => {
    const reader = await user()
    const tag = id8()
    const [team] = await db.insert(teams).values({ name: `Page ${tag}`, slug: `page-${tag}` }).returning()
    made.teams.push(team!.id)
    await db.insert(teamMembers).values({ teamId: team!.id, userId: reader, role: `member` })
    const complete = async (provider: `github` | `ecode`, count: number) => {
      const name = `${provider}-${tag}-${count}`
      const [repo] = await db
        .insert(repositories)
        .values({ teamId: team!.id, fullName: `page/${name}`, defaultBranch: `main`, provider })
        .returning()
      const [pr] = await db
        .insert(pullRequests)
        .values({
          teamId: team!.id,
          repositoryId: repo!.id,
          number: 1,
          url: `https://github.com/page/${name}/pull/1`,
          head: `feature`,
          base: `main`,
        })
        .returning()
      const file = { previousPath: null, change: `modified` as const, headSha: `c1`, ...patch(`x`) }
      setForgeForTests(() =>
        partialForgeForTests({
          kind: provider,
          ...at(`c1`),
          files: async () => Array.from({ length: count }, (_, i) => ({ ...file, path: `f${i}.ts` })),
        })
      )
      return (await reviewPullRequestFiles({ userId: reader, pullRequestId: pr!.id })).complete
    }
    expect(await complete(`github`, 99)).toBe(true)
    expect(await complete(`github`, 100)).toBe(false)
    expect(await complete(`ecode`, 100)).toBe(true)
  })

  it(`a new commit makes a changed file unread again; marks stay private and never touch the PR`, async () => {
    const [reader, other, stranger] = [await user(), await user(), await user()]
    const tag = id8()
    const [team] = await db.insert(teams).values({ name: `Viewed ${tag}`, slug: `viewed-${tag}` }).returning()
    made.teams.push(team!.id)
    await db.insert(teamMembers).values([reader, other].map((userId) => ({ teamId: team!.id, userId, role: `member` as const })))
    const [repo] = await db
      .insert(repositories)
      .values({ teamId: team!.id, fullName: `viewed/${tag}`, defaultBranch: `main` })
      .returning()
    const [pr] = await db
      .insert(pullRequests)
      .values({
        teamId: team!.id,
        repositoryId: repo!.id,
        number: 1,
        url: `https://github.com/viewed/${tag}/pull/1`,
        head: `feature`,
        base: `main`,
      })
      .returning()
    const pullRequestId = pr!.id
    const read = async (userId: string) => (await reviewPullRequestFiles({ userId, pullRequestId })).files
    const states = async (userId: string) => (await read(userId)).map((file) => file.viewed)

    push(`c1`, `one`, `two`)
    for (const file of await read(reader)) {
      await setPullRequestFileViewed({ userId: reader, pullRequestId, viewKey: file.viewKey!, viewed: true })
    }
    expect(await states(reader)).toEqual([true, true])
    expect(await states(other)).toEqual([false, false])

    push(`c2`, `one, changed`, `two`)
    expect(await states(reader)).toEqual([false, true])

    const [, b] = await read(reader)
    await setPullRequestFileViewed({ userId: reader, pullRequestId, viewKey: b!.viewKey!, viewed: false })
    expect(await states(reader)).toEqual([false, false])

    await expect(
      setPullRequestFileViewed({ userId: stranger, pullRequestId, viewKey: b!.viewKey!, viewed: true })
    ).rejects.toThrow()
    const [after] = await db.select().from(pullRequests).where(eq(pullRequests.id, pullRequestId))
    expect(after).toEqual(pr)
    const rows = await db.select().from(pullRequestViewedFiles).where(eq(pullRequestViewedFiles.pullRequestId, pullRequestId))
    expect(rows.every((row) => row.userId === reader)).toBe(true)
  })
})
