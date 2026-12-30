// @vitest-environment node
// Invite links against the real migrated Postgres: a link stands as long as
// its maker owns the team. And what takes a signed-in browser or app.
import { randomBytes } from "node:crypto"
import { afterAll, describe, expect, it } from "vitest"
import { and, eq, inArray, sql } from "drizzle-orm"
import { probeRealDb } from "@/test/real-db"

process.env.BETTER_AUTH_URL = `http://localhost:3000`
process.env.BETTER_AUTH_SECRET ||= `real-db-standing-secret-0123456789`

const ready = await probeRealDb(`SELECT to_regclass('team_invites') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[team-standing.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { teamInvites, teamMembers, teams, users } = await import(`@/db/schema`)
const { auth } = await import(`@/lib/auth`)
const { teamInvitesRouter } = await import(`@/lib/trpc/team-invites`)
const { teamMembersRouter } = await import(`@/lib/trpc/team-members`)
const { usersRouter } = await import(`@/lib/trpc/users`)
const { createPlaceholderMember } = await import(`@/lib/placeholder-members`)
const { guardAndCleanupTeamsForUserDeletion } = await import(`@/lib/account-deletion`)
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)

const madeTeams: string[] = []
afterAll(async () => {
  if (!ready.ok) return
  if (madeTeams.length) await db.delete(teams).where(inArray(teams.id, madeTeams))
  await db.execute(sql`DELETE FROM users WHERE email LIKE '%@standing.test'`)
})

async function person() {
  const { internalAdapter } = await auth.$context
  const email = `standing-${randomBytes(6).toString(`hex`)}@standing.test`
  const user = await internalAdapter.createUser({ email, name: `Standing`, emailVerified: true }, { method: `email-otp` })
  const session = await internalAdapter.createSession(user.id)
  const ctx = { session: { user, session }, db, request: new Request(`http://localhost:3000`) } as never
  return { id: user.id, invites: teamInvitesRouter.createCaller(ctx), members: teamMembersRouter.createCaller(ctx), users: usersRouter.createCaller(ctx) }
}
type Person = Awaited<ReturnType<typeof person>>

async function teamOf(...owners: Person[]) {
  const [team] = await db.insert(teams).values({ name: `Standing`, slug: `standing-${randomBytes(5).toString(`hex`)}` }).returning({ id: teams.id })
  madeTeams.push(team!.id)
  await db.insert(teamMembers).values(owners.map(({ id }) => ({ teamId: team!.id, userId: id, role: `owner` as const })))
  invalidateMembershipCaches()
  return team!.id
}
const seat = async (teamId: string, { id }: Person) =>
  (await db.select().from(teamMembers).where(and(eq(teamMembers.teamId, teamId), eq(teamMembers.userId, id))))[0]
const link = async (by: Person, teamId: string, role: `owner` | `member` = `member`) => (await by.invites.create({ teamId, role })).token
const EXPIRED = { message: `Invite has expired` }

describe.skipIf(!ready.ok)(`invite links and their maker`, () => {
  it.each([`removed`, `left`, `made a member`] as const)(`end when the maker is %s; other owners' links stay`, async (how) => {
    const [maker, owner, guest] = [await person(), await person(), await person()]
    const team = await teamOf(maker, owner)
    const elsewhere = await teamOf(maker)
    const [asOwner, asMember, others, inOtherTeam] = [await link(maker, team, `owner`), await link(maker, team), await link(owner, team), await link(maker, elsewhere)]
    const { id: memberId } = (await seat(team, maker))!
    if (how === `removed`) await owner.members.remove({ memberId })
    if (how === `left`) await maker.members.remove({ memberId })
    if (how === `made a member`) await owner.members.updateRole({ memberId, role: `member` })

    for (const token of [asOwner, asMember]) {
      expect((await guest.invites.getByToken({ token })).invite.expiresAt.getTime()).toBeLessThanOrEqual(Date.now())
      await expect(guest.invites.accept({ token })).rejects.toMatchObject(EXPIRED)
    }
    if (how !== `made a member`) await expect(maker.invites.accept({ token: asOwner })).rejects.toMatchObject(EXPIRED)
    expect(await seat(team, guest)).toBeUndefined()
    await guest.invites.accept({ token: others })
    expect((await seat(team, guest))!.role).toBe(`member`)
    await guest.invites.accept({ token: inOtherTeam })
    expect(await seat(elsewhere, guest)).toBeDefined()
  })

  it(`a link left open from before reads as expired too`, async () => {
    const [maker, owner, guest] = [await person(), await person(), await person()]
    const team = await teamOf(maker, owner)
    const token = await link(maker, team, `owner`)
    await db.delete(teamMembers).where(eq(teamMembers.id, (await seat(team, maker))!.id))
    expect((await guest.invites.getByToken({ token })).invite.expiresAt.getTime()).toBeLessThanOrEqual(Date.now())
    await expect(guest.invites.accept({ token })).rejects.toMatchObject(EXPIRED)
    const [row] = await db.select().from(teamInvites).where(eq(teamInvites.token, token))
    expect(row!.acceptedAt).toBeNull()
  })

  it(`an accept waits for a removal under way, then finds the link expired`, async () => {
    const [maker, owner, guest] = [await person(), await person(), await person()]
    const team = await teamOf(maker, owner)
    const token = await link(maker, team, `owner`)
    let go!: () => void
    const held = new Promise<void>((resolve) => (go = resolve))
    let gone!: (pid: number) => void
    const deleted = new Promise<number>((resolve) => (gone = resolve))
    const removing = db.transaction(async (tx) => {
      const pid = Number((await tx.execute(sql`SELECT pg_backend_pid() AS pid`)).rows[0]!.pid)
      await tx.delete(teamMembers).where(and(eq(teamMembers.teamId, team), eq(teamMembers.userId, maker.id)))
      gone(pid)
      await held
    })
    const pid = await deleted
    const joining = guest.invites.accept({ token }).then(
      () => `joined`,
      (e: Error) => e.message
    )
    try {
      await expect
        .poll(async () => Number((await db.execute(sql`SELECT count(*) AS n FROM pg_stat_activity WHERE ${pid}::int = ANY(pg_blocking_pids(pid))`)).rows[0]!.n), { timeout: 4000 })
        .toBeGreaterThan(0)
    } finally {
      go()
    }
    await removing
    expect(await joining).toBe(EXPIRED.message)
    expect(await seat(team, guest)).toBeUndefined()
  })

  it(`a used link still reads as used, and an owner made again makes new ones`, async () => {
    const [maker, owner, guest] = [await person(), await person(), await person()]
    const team = await teamOf(maker, owner)
    const [used, open] = [await link(maker, team), await link(maker, team)]
    await guest.invites.accept({ token: used })
    const { id: memberId } = (await seat(team, maker))!
    await owner.members.updateRole({ memberId, role: `member` })
    const read = (await guest.invites.getByToken({ token: used })).invite
    expect(read.acceptedAt).not.toBeNull()
    expect(read.expiresAt.getTime()).toBeGreaterThan(Date.now())
    await owner.members.updateRole({ memberId, role: `owner` })
    const late = await person()
    await expect(late.invites.accept({ token: open })).rejects.toMatchObject(EXPIRED)
    await late.invites.accept({ token: await link(maker, team) })
    expect(await seat(team, late)).toBeDefined()
  })

  it(`whom they invited as an owner and who has not joined stays as a member; another owner's stays an owner`, async () => {
   for (const how of [`removed`, `deleted`]) {
    const [maker, owner] = [await person(), await person()]
    const team = await teamOf(maker, owner)
    const invited = async (by: Person, joined = false) => {
      const { userId } = await db.transaction((tx) =>
        createPlaceholderMember(tx, { teamId: team, role: `owner`, identity: { email: `ph-${randomBytes(6).toString(`hex`)}@standing.test`, name: `Ph` } })
      )
      await db.insert(teamInvites).values({ teamId: team, invitedById: by.id, role: `owner`, placeholderUserId: userId, token: randomBytes(16).toString(`hex`), expiresAt: new Date(Date.now() + 60_000), acceptedAt: joined ? new Date() : null })
      if (joined) await db.update(users).set({ placeholderAt: null }).where(eq(users.id, userId))
      return userId
    }
    const [open, joined, others] = [await invited(maker), await invited(maker, true), await invited(owner)]
    if (how === `removed`) await owner.members.remove({ memberId: (await seat(team, maker))!.id })
    else await maker.users.deleteAccount({ confirm: true })
    const role = async (id: string) => (await seat(team, { id } as Person))?.role
    expect([await role(open), await role(joined), await role(others)]).toEqual([`member`, `owner`, `owner`])
   }
  })

  it.each([`accepts their link`, `leaves`, `is demoted`] as const)(`while an account is being deleted, who %s waits for it`, async (what) => {
    const [maker, owner, guest] = [await person(), await person(), await person()]
    const team = await teamOf(maker, owner)
    const token = randomBytes(16).toString(`hex`)
    const { userId: invited } = await db.transaction((tx) =>
      createPlaceholderMember(tx, { teamId: team, role: `owner`, identity: { email: `ph-${randomBytes(6).toString(`hex`)}@standing.test`, name: `Ph` } })
    )
    await db.insert(teamInvites).values({ teamId: team, invitedById: maker.id, role: `owner`, placeholderUserId: invited, token, expiresAt: new Date(Date.now() + 60_000) })
    const ownerSeat = (await seat(team, owner))!.id
    let go!: () => void
    const held = new Promise<void>((resolve) => (go = resolve))
    let cleaned!: (pid: number) => void
    const ready = new Promise<number>((resolve) => (cleaned = resolve))
    const deleting = db.transaction(async (tx) => {
      const pid = Number((await tx.execute(sql`SELECT pg_backend_pid() AS pid`)).rows[0]!.pid)
      await guardAndCleanupTeamsForUserDeletion(tx as never, maker.id, `self`)
      cleaned(pid)
      await held
      await tx.delete(users).where(eq(users.id, maker.id))
    })
    const pid = await ready
    const second = (
      what === `accepts their link`
        ? guest.invites.accept({ token })
        : what === `leaves`
          ? owner.members.remove({ memberId: ownerSeat })
          : owner.members.updateRole({ memberId: ownerSeat, role: `member` })
    ).then(
      () => `ok`,
      (e: Error & { code?: string }) => e.code
    )
    try {
      await expect
        .poll(async () => Number((await db.execute(sql`SELECT count(*) AS n FROM pg_stat_activity WHERE ${pid}::int = ANY(pg_blocking_pids(pid))`)).rows[0]!.n), { timeout: 4000 })
        .toBeGreaterThan(0)
    } finally {
      go()
    }
    await deleting
    // The other owner is the last one by then; the link went with its maker.
    expect(await second).toBe(`BAD_REQUEST`)
    expect((await seat(team, owner))!.role).toBe(`owner`)
    expect((await seat(team, { id: invited } as Person))!.role).toBe(`member`)
    expect(await seat(team, guest)).toBeUndefined()
  })

  it(`someone who has not joined is no other owner: the last one who has cannot go`, async () => {
    const maker = await person()
    const team = await teamOf(maker)
    const { userId } = await db.transaction((tx) =>
      createPlaceholderMember(tx, { teamId: team, role: `owner`, identity: { email: `ph-${randomBytes(6).toString(`hex`)}@standing.test`, name: `Ph` } })
    )
    const memberId = (await seat(team, maker))!.id
    await expect(maker.members.remove({ memberId })).rejects.toMatchObject({ code: `BAD_REQUEST` })
    await expect(maker.members.updateRole({ memberId, role: `member` })).rejects.toMatchObject({ code: `BAD_REQUEST` })
    await maker.members.updateRole({ memberId: (await seat(team, { id: userId } as Person))!.id, role: `member` })
    expect((await seat(team, maker))!.role).toBe(`owner`)
  })
})

describe.skipIf(!ready.ok)(`what takes a signed-in browser or app`, () => {
  it(`deleting the account: a key is refused, a sign-in goes through`, async () => {
    const me = await person()
    const { key } = await auth.api.createApiKey({ body: { userId: me.id, name: `k`, expiresIn: null, metadata: { kind: `personal` } } })
    const session = await auth.api.getSession({ headers: new Headers({ "x-api-key": key }) })
    expect(session!.user.id).toBe(me.id)
    const withKey = usersRouter.createCaller({ session, db, request: new Request(`http://localhost:3000`) } as never)
    await expect(withKey.deleteAccount({ confirm: true })).rejects.toMatchObject({ code: `FORBIDDEN` })
    const still = () => db.select({ id: users.id }).from(users).where(eq(users.id, me.id))
    expect(await still()).toHaveLength(1)
    expect(await me.users.deleteAccount({ confirm: true })).toEqual({ ok: true })
    expect(await still()).toEqual([])
  })

  it(`keys are not made, read or changed over the account routes`, async () => {
    const me = await person()
    const token = ((await (await auth.$context).internalAdapter.listSessions(me.id))[0] as { token: string }).token
    const { id } = await auth.api.createApiKey({ body: { userId: me.id, name: `k`, expiresIn: null, metadata: { kind: `personal` } } })
    for (const [method, path] of [
      [`POST`, `/api-key/create`],
      [`POST`, `/api-key/update`],
      [`POST`, `/api-key/delete`],
      [`GET`, `/api-key/list`],
      [`GET`, `/api-key/get?id=${id}`],
    ] as const) {
      const answer = await auth.handler(
        new Request(`http://localhost:3000/api/auth${path}`, {
          method,
          headers: { origin: `http://localhost:3000`, authorization: `Bearer ${token}`, "content-type": `application/json` },
          body: method === `POST` ? JSON.stringify({ keyId: id, name: `new` }) : undefined,
        })
      )
      expect(answer.status, path).toBe(404)
    }
    expect((await me.users.listPersonalApiKeys()).keys.map((row) => row.name)).toEqual([`k`])
  })
})
