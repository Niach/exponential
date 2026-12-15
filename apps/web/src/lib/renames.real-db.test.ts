// @vitest-environment node
// #EXP-2767 + FEED-390 (fixtures/renames.json) against the REAL migrated
// Postgres with the custom triggers: a board's slug/prefix rename keeps the
// old ones (`boards_previous_names`) and re-identifies its issues
// (`boards_reidentify_issues`); the old identifier still resolves (issue
// refs, links, pr-sync's branch match) and an old board link 301s; a team
// slug rename moves its hosted repos' full names and the old `exp://`
// remote still answers; the router refuses names another board or team
// holds now or held before.
import { afterAll, describe, expect, it, vi } from "vitest"
import { eq, inArray, sql } from "drizzle-orm"
import { RENAMES_COPY } from "@exp/domain-contract/renames"
import { db } from "@/db/connection"
import { boards, issues, repositories, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

vi.mock(`@/lib/issue-embeddings/recompute`, () => ({ scheduleIssueEmbedding: () => {} }))

const ready = await probeRealDb(`
  SELECT EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'boards_reidentify_issues')
     AND EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'teams_previous_slugs') AS ok
`)
if (!ready.ok) console.info(`[renames.real-db] skipped: ${ready.reason}`)

const { boardsRouter } = await import(`@/lib/trpc/boards`)
const { teamsRouter } = await import(`@/lib/trpc/teams`)
const { resolveIssueLink, resolveIssueReference } = await import(`@/lib/issue-resolver`)
const { findIssueIdByIdentifier } = await import(`@/lib/integrations/pr-sync`)
const { repositoryByRemote } = await import(`@/lib/ecode/git-store`)
const { boardRestRedirect, forgetRenamedBoards } = await import(`@/lib/team-slug-redirect`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }

async function user(): Promise<string> {
  const id = `rename-test-${id8()}`
  await db.execute(sql`
    INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at)
    VALUES (${id}, 'Tester', ${`${id}@rename.test`}, true, false, now(), now())
  `)
  made.users.push(id)
  return id
}

async function world() {
  const owner = await user()
  const tag = id8()
  const [team] = await db.insert(teams).values({ name: `Rename`, slug: `rn-${tag}` }).returning()
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
  // Prefixes are team-unique, so fixed ones are safe inside a fresh team.
  const [charm] = await db.insert(boards).values({ teamId: team!.id, name: `Charm`, slug: `charm`, prefix: `CHRM` }).returning()
  const [arc] = await db.insert(boards).values({ teamId: team!.id, name: `ARC`, slug: `arc`, prefix: `ARC` }).returning()
  const issue = async (boardId: string) =>
    (await db.insert(issues).values({ boardId, teamId: team!.id, title: `Subject`, creatorId: owner }).returning())[0]!
  return { owner, team: team!, charm: charm!, arc: arc!, issue }
}

const ctx = (userId: string) => ({ session: { user: { id: userId } }, db, request: new Request(`http://x.test`) }) as never

afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  if (made.users.length) await db.execute(sql`DELETE FROM users WHERE id IN ${sql.raw(`('${made.users.join(`','`)}')`)}`)
})

describe.skipIf(!ready.ok)(`board and team renames (#EXP-2767)`, () => {
  it(`a board's prefix and slug rename keeps the old ones and old refs resolve`, async () => {
    const w = await world()
    const first = await w.issue(w.charm.id)
    const second = await w.issue(w.charm.id)
    const boardsCaller = boardsRouter.createCaller(ctx(w.owner))

    await boardsCaller.update({ boardId: w.charm.id, slug: `arc-program`, prefix: `arcp` })
    const [board] = await db.select().from(boards).where(eq(boards.id, w.charm.id))
    expect(board).toMatchObject({ slug: `arc-program`, prefix: `ARCP`, previousSlugs: [`charm`], previousPrefixes: [`CHRM`] })
    const rows = await db.select({ id: issues.id, identifier: issues.identifier }).from(issues).where(eq(issues.boardId, w.charm.id))
    expect(new Map(rows.map((row) => [row.id, row.identifier]))).toEqual(
      new Map([
        [first.id, `ARCP-${first.number}`],
        [second.id, `ARCP-${second.number}`],
      ])
    )

    // The old identifier: refs, links (by the team's slug), branch match.
    await expect(resolveIssueReference(w.owner, `chrm-${second.number}`)).resolves.toBe(second.id)
    await expect(resolveIssueLink(w.owner, { teamSlug: w.team.slug, identifier: `CHRM-${first.number}` })).resolves.toMatchObject({
      issueId: first.id,
      identifier: `ARCP-${first.number}`,
      boardSlug: `arc-program`,
    })
    const [repo] = await db
      .insert(repositories)
      .values({ teamId: w.team.id, fullName: `${w.team.slug}/code`, provider: `ecode`, defaultBranch: `main` })
      .returning()
    await expect(findIssueIdByIdentifier(repo!.fullName, `CHRM-${first.number}`)).resolves.toBe(first.id)

    // Old board links 301 to the current slug and identifier.
    forgetRenamedBoards()
    await expect(boardRestRedirect(db, w.team.slug, `/boards/charm/issues/CHRM-${first.number}`)).resolves.toBe(
      `/boards/arc-program/issues/ARCP-${first.number}`
    )
    await expect(boardRestRedirect(db, w.team.slug, `/boards/arc-program`)).resolves.toBeNull()

    // A new issue takes the new prefix.
    const third = await w.issue(w.charm.id)
    expect(third.identifier).toBe(`ARCP-${third.number}`)

    // Taken: another board's current or previous prefix and slug; a new
    // board never takes a previous prefix.
    await expect(boardsCaller.update({ boardId: w.arc.id, prefix: `CHRM` })).rejects.toThrow(RENAMES_COPY.prefixTaken)
    await expect(boardsCaller.update({ boardId: w.arc.id, prefix: `ARCP` })).rejects.toThrow(RENAMES_COPY.prefixTaken)
    await expect(boardsCaller.update({ boardId: w.arc.id, slug: `charm` })).rejects.toThrow(RENAMES_COPY.slugTaken)
    await expect(boardsCaller.create({ teamId: w.team.id, name: `Again`, prefix: `CHRM` })).rejects.toThrow(RENAMES_COPY.prefixTaken)

    // Renaming back drops the previous entry.
    await boardsCaller.update({ boardId: w.charm.id, prefix: `CHRM` })
    const [back] = await db.select().from(boards).where(eq(boards.id, w.charm.id))
    expect(back).toMatchObject({ prefix: `CHRM`, previousPrefixes: [`ARCP`] })
  })

  it(`a team slug rename moves its hosted repos and keeps the old remote`, async () => {
    const w = await world()
    const old = w.team.slug
    const [repo] = await db
      .insert(repositories)
      .values({ teamId: w.team.id, fullName: `${old}/easy-bizz`, provider: `ecode`, defaultBranch: `main`, remoteUrl: `exp://${old}/easy-bizz` })
      .returning()
    const next = `nx-${id8()}`
    await teamsRouter.createCaller(ctx(w.owner)).update({ teamId: w.team.id, slug: next })
    const [team] = await db.select().from(teams).where(eq(teams.id, w.team.id))
    expect(team).toMatchObject({ slug: next, previousSlugs: [old] })
    const [moved] = await db.select().from(repositories).where(eq(repositories.id, repo!.id))
    expect(moved).toMatchObject({ fullName: `${next}/easy-bizz`, remoteUrl: `exp://${next}/easy-bizz` })
    await expect(repositoryByRemote(old, `easy-bizz`)).resolves.toMatchObject({ id: repo!.id })
    await expect(repositoryByRemote(next, `easy-bizz`)).resolves.toMatchObject({ id: repo!.id })

    // Another team may not take either slug.
    const other = await world()
    const otherTeams = teamsRouter.createCaller(ctx(other.owner))
    await expect(otherTeams.update({ teamId: other.team.id, slug: old })).rejects.toThrow(RENAMES_COPY.slugTaken)
    await expect(otherTeams.update({ teamId: other.team.id, slug: next })).rejects.toThrow(RENAMES_COPY.slugTaken)
  })
})
