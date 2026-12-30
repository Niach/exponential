// @vitest-environment node
// The role an accepted invite gives when the invited address already holds a
// placeholder seat of the team.
import { afterAll, describe, expect, it } from "vitest"
import { and, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { repositories, teamInvites, teamMembers, teams } from "@/db/schema"
import { probeRealDb } from "@/test/real-db"
import { createPlaceholderMember } from "@/lib/placeholder-members"
import { teamInvitesRouter } from "@/lib/trpc/team-invites"

const ready = await probeRealDb(`SELECT to_regclass('team_invites') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[team-invites.real-db] skipped: ${ready.reason}`)

const id8 = () => crypto.randomUUID().slice(0, 8)
const made = { teams: [] as string[], users: [] as string[] }
afterAll(async () => {
  if (!ready.ok) return
  if (made.teams.length) await db.delete(teams).where(inArray(teams.id, made.teams))
  for (const id of made.users) await db.execute(sql`DELETE FROM users WHERE id = ${id}`)
})
async function user(): Promise<string> {
  const id = `invites-${id8()}`
  await db.execute(sql`INSERT INTO users (id, name, email, email_verified, is_admin, created_at, updated_at) VALUES (${id}, 'Ada', ${`${id}@invites.test`}, true, false, now(), now())`)
  made.users.push(id)
  return id
}
const as = (id: string) =>
  teamInvitesRouter.createCaller({ session: { user: { id, email: `${id}@invites.test`, name: `Ada` }, session: { id: `s` } }, db, serverActor: true, request: new Request(`http://x.test`) } as never)

async function seat(seatRole: `owner` | `member`) {
  const [owner, other] = [await user(), await user()]
  const [team] = await db.insert(teams).values({ name: `Invites`, slug: `invites-${id8()}` }).returning({ id: teams.id })
  made.teams.push(team!.id)
  await db.insert(teamMembers).values({ teamId: team!.id, userId: owner, role: `owner` })
  const email = `guest-${id8()}@invites.test`
  const { userId } = await createPlaceholderMember(db, { teamId: team!.id, role: seatRole, identity: { name: `Guest`, email } })
  made.users.push(userId)
  return { owner, other, teamId: team!.id, email, placeholderUserId: userId }
}
const roleOf = async (teamId: string, userId: string) =>
  (await db.select({ role: teamMembers.role }).from(teamMembers).where(and(eq(teamMembers.teamId, teamId), eq(teamMembers.userId, userId))))[0]?.role

describe.skipIf(!ready.ok)(`an invite for an address that already holds a seat`, () => {
  it(`gives another account no more than the invite says`, async () => {
    for (const [seatRole, invited, gets] of [[`owner`, `member`, `member`], [`member`, `member`, `member`], [`member`, `owner`, `member`], [`owner`, `owner`, `owner`]] as const) {
      const s = await seat(seatRole)
      const { token } = await as(s.owner).create({ teamId: s.teamId, role: invited, email: s.email })
      await as(s.other).accept({ token })
      expect([seatRole, invited, await roleOf(s.teamId, s.other)]).toEqual([seatRole, invited, gets])
    }
  })

  it(`a resent invite is for the seat they have`, async () => {
    for (const seatRole of [`owner`, `member`] as const) {
      const s = await seat(seatRole)
      const { invite, token } = await as(s.owner).create({ teamId: s.teamId, email: s.email, placeholderUserId: s.placeholderUserId })
      expect((await db.select().from(teamInvites).where(eq(teamInvites.id, invite!.id)))[0]!.role).toBe(seatRole)
      await as(s.other).accept({ token })
      expect(await roleOf(s.teamId, s.other)).toBe(seatRole)
    }
  })

  it(`an owner's seat is resent like a new owner is invited: in the web app where the team is protected`, async () => {
    const s = await seat(`owner`)
    await db.insert(repositories).values({ teamId: s.teamId, provider: `ecode`, fullName: `invites/${id8()}`, ciConfig: { protectedDefaultBranch: true } } as never)
    await expect(as(s.owner).create({ teamId: s.teamId, role: `owner`, email: `new-${s.email}` })).rejects.toMatchObject({ code: `FORBIDDEN` })
    await expect(as(s.owner).create({ teamId: s.teamId, email: s.email, placeholderUserId: s.placeholderUserId })).rejects.toMatchObject({ code: `FORBIDDEN` })
    expect(await db.select().from(teamInvites).where(eq(teamInvites.teamId, s.teamId))).toHaveLength(0)
  })

  it(`never leaves the team without an owner`, async () => {
    const s = await seat(`owner`)
    const { token } = await as(s.owner).create({ teamId: s.teamId, role: `member`, email: s.email })
    await db.delete(teamMembers).where(and(eq(teamMembers.teamId, s.teamId), eq(teamMembers.userId, s.owner)))
    await expect(as(s.other).accept({ token })).rejects.toMatchObject({ code: `BAD_REQUEST` })
    expect(await roleOf(s.teamId, s.placeholderUserId)).toBe(`owner`)
    expect(await roleOf(s.teamId, s.other)).toBeUndefined()
  })
})
