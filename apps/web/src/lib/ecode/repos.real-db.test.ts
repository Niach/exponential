// @vitest-environment node
import { afterAll, describe, expect, it } from "vitest"
import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { pullRequests, teamMembers, teams, users } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"

// #EXP-2192: a hosted repo created through MCP (`repositories.create`) had
// no sharer, so only owners could manage it; its creator is its sharer, as
// a GitHub connect makes the connector (EXP-557).

const ready = await probeRealDb(`SELECT to_regclass('public.repositories') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[ecode repos.real-db] skipped: ${ready.reason}`)

const { createEcodeRepository } = await import(`@/lib/ecode/repos`)

const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  if (!ready.ok) return
  for (const id of made.teams) await db.delete(teams).where(eq(teams.id, id))
  for (const id of made.users) await db.delete(users).where(eq(users.id, id))
})

describe.skipIf(!ready.ok)(`createEcodeRepository`, () => {
  it(`makes the creator the repo's sharer`, async () => {
    const slug = `er-${crypto.randomUUID().slice(0, 8)}`
    const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
    made.teams.push(team!.id)
    const userId = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id: userId, name: slug, email: `${slug}@example.com` })
    made.users.push(userId)
    await db.insert(teamMembers).values({ teamId: team!.id, userId, role: `owner` })
    const row = await createEcodeRepository(userId, { teamId: team!.id, name: `dogfood` })
    expect(row).toMatchObject({ provider: `ecode`, fullName: `${slug}/dogfood`, sharedByUserId: userId })
  })
})

// #EXP-2745: a rename keeps the row (PRs, CI, sessions) and the old name
// resolving: `exp://<team>/<old>` (repositoryByRemote) and the PR urls.
describe.skipIf(!ready.ok)(`renameEcodeRepository`, () => {
  async function ownerTeam() {
    const slug = `rn-${crypto.randomUUID().slice(0, 8)}`
    const [team] = await db.insert(teams).values({ name: slug, slug }).returning({ id: teams.id })
    made.teams.push(team!.id)
    const userId = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id: userId, name: slug, email: `${slug}@example.com` })
    made.users.push(userId)
    await db.insert(teamMembers).values({ teamId: team!.id, userId, role: `owner` })
    return { slug, teamId: team!.id, userId }
  }

  it(`renames name, slug, remote and PR urls; the old remote still resolves`, async () => {
    const { renameEcodeRepository } = await import(`@/lib/ecode/repos`)
    const { repositoryByRemote } = await import(`@/lib/ecode/git-store`)
    const { ecodePullUrl } = await import(`@/lib/ecode/ecode-host`)
    const { slug, teamId, userId } = await ownerTeam()
    const repo = await createEcodeRepository(userId, { teamId, name: `legacy-os` })
    const [pr] = await db
      .insert(pullRequests)
      .values({ teamId, repositoryId: repo.id, number: 3, url: ecodePullUrl(repo.fullName, 3), head: `exp/A-1`, base: `main` })
      .returning()

    const renamed = await renameEcodeRepository(userId, { repositoryId: repo.id, name: `arc-os` })
    expect(renamed).toMatchObject({ id: repo.id, fullName: `${slug}/arc-os`, slug: `arc-os`, remoteUrl: `exp://${slug}/arc-os` })
    expect(renamed.providerConfig).toMatchObject({ formerNames: [{ name: `legacy-os`, slug: `legacy-os` }] })
    const [moved] = await db.select().from(pullRequests).where(eq(pullRequests.id, pr!.id))
    expect(moved!.url).toBe(ecodePullUrl(`${slug}/arc-os`, 3))
    expect(await repositoryByRemote(slug, `arc-os`)).toMatchObject({ id: repo.id })
    expect(await repositoryByRemote(slug, `legacy-os`)).toMatchObject({ id: repo.id })

    // A new repo taking the old name wins it.
    const reused = await createEcodeRepository(userId, { teamId, name: `legacy-os` })
    expect(await repositoryByRemote(slug, `legacy-os`)).toMatchObject({ id: reused.id })
    // Its PR #3 cannot clash with the renamed repo's (that url moved).
    await db.insert(pullRequests).values({ teamId, repositoryId: reused.id, number: 3, url: ecodePullUrl(reused.fullName, 3), head: `exp/A-2`, base: `main` })

    await expect(renameEcodeRepository(userId, { repositoryId: repo.id, name: `legacy-os` })).rejects.toMatchObject({ code: `CONFLICT` })
    // A rename back to a free former name takes it again.
    const back = await renameEcodeRepository(userId, { repositoryId: reused.id, name: `other` })
    const restored = await renameEcodeRepository(userId, { repositoryId: repo.id, name: `legacy-os` })
    expect(restored).toMatchObject({ fullName: `${slug}/legacy-os`, providerConfig: { formerNames: [{ name: `arc-os`, slug: `arc-os` }] } })
    expect(back.slug).toBe(`other`)
  })

  it(`refuses a member who is not an owner`, async () => {
    const { renameEcodeRepository } = await import(`@/lib/ecode/repos`)
    const { teamId, userId } = await ownerTeam()
    const repo = await createEcodeRepository(userId, { teamId, name: `tools` })
    const memberId = `u-${crypto.randomUUID()}`
    await db.insert(users).values({ id: memberId, name: `m`, email: `${memberId}@example.com` })
    made.users.push(memberId)
    await db.insert(teamMembers).values({ teamId, userId: memberId, role: `member` })
    await expect(renameEcodeRepository(memberId, { repositoryId: repo.id, name: `tools2` })).rejects.toBeTruthy()
  })
})
