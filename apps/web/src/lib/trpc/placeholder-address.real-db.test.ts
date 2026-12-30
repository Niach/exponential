// @vitest-environment node
// Correcting an invited person's address, and that person signing in.
import { randomBytes } from "node:crypto"
import { afterAll, describe, expect, it } from "vitest"
import { eq, sql } from "drizzle-orm"
import { probeRealDb } from "@/test/real-db"

process.env.BETTER_AUTH_URL = `http://localhost:3000`
process.env.BETTER_AUTH_SECRET ||= `real-db-address-secret-0123456789`

const ready = await probeRealDb(`SELECT to_regclass('team_invites') IS NOT NULL AS ok`)
if (!ready.ok) console.info(`[placeholder-address.real-db] skipped: ${ready.reason}`)

const { db } = await import(`@/db/connection`)
const { teamMembers, teams, users } = await import(`@/db/schema`)
const { verifications } = await import(`@/db/auth-schema`)
const { auth } = await import(`@/lib/auth`)
const { createPlaceholderMember } = await import(`@/lib/placeholder-members`)
const { teamInvitesRouter } = await import(`@/lib/trpc/team-invites`)
const { invalidateMembershipCaches } = await import(`@/lib/auth/membership-cache`)

const made: string[] = []
afterAll(async () => {
  if (!ready.ok) return
  for (const id of made) await db.delete(teams).where(eq(teams.id, id))
  await db.execute(sql`DELETE FROM users WHERE email LIKE '%@address.test'`)
})
const address = () => `a-${randomBytes(6).toString(`hex`)}@address.test`

async function world() {
  const { internalAdapter } = await auth.$context
  const owner = await internalAdapter.createUser({ email: address(), name: `Owner`, emailVerified: true }, { method: `email-otp` })
  const session = await internalAdapter.createSession(owner.id)
  const [team] = await db.insert(teams).values({ name: `Address`, slug: `address-${randomBytes(5).toString(`hex`)}` }).returning({ id: teams.id })
  const teamId = team!.id
  made.push(teamId)
  await db.insert(teamMembers).values({ teamId, userId: owner.id, role: `owner` })
  invalidateMembershipCaches()
  const email = address()
  const { userId } = await db.transaction((tx) => createPlaceholderMember(tx, { teamId, role: `member`, identity: { email, name: `P` } }))
  const caller = teamInvitesRouter.createCaller({ session: { user: owner, session }, db, request: new Request(`http://localhost:3000`) } as never)
  return {
    email,
    userId,
    correct: (to: string) => caller.create({ teamId, role: `member`, placeholderUserId: userId, email: to }),
    emailNow: async () => (await db.select({ email: users.email }).from(users).where(eq(users.id, userId)))[0]!.email,
  }
}
const JOINED = { message: `That member has already joined.` }

describe.skipIf(!ready.ok)(`an invited person's address`, () => {
  it(`is corrected until they sign in, never after`, async () => {
    const w = await world()
    const to = address()
    await w.correct(to)
    expect(await w.emailNow()).toBe(to)
    await (await auth.$context).internalAdapter.createSession(w.userId)
    await expect(w.correct(address())).rejects.toMatchObject(JOINED)
    // Also while the row still says they have not.
    await db.update(users).set({ placeholderAt: new Date() }).where(eq(users.id, w.userId))
    await expect(w.correct(address())).rejects.toMatchObject(JOINED)
    expect(await w.emailNow()).toBe(to)
  })

  it(`takes the links mailed to the address before along`, async () => {
    const w = await world()
    const other = await world()
    const link = async (userId: string) => {
      const identifier = `reset-password:${randomBytes(8).toString(`hex`)}`
      await (await auth.$context).internalAdapter.createVerificationValue({ identifier, value: userId, expiresAt: new Date(Date.now() + 3_600_000) })
      return identifier
    }
    const [own, elses] = [await link(w.userId), await link(other.userId)]
    const stands = async (identifier: string) => (await db.select().from(verifications).where(eq(verifications.identifier, identifier))).length
    await w.correct(address())
    expect([await stands(own), await stands(elses)]).toEqual([0, 1])
  })

  it(`takes a link along that was asked for just before`, async () => {
    const w = await world()
    const context = await auth.$context
    const asked = async () => {
      const user = (await db.select({ id: users.id, email: users.email }).from(users).where(eq(users.id, w.userId)))[0]!
      const token = randomBytes(12).toString(`hex`)
      return { user, token, url: `http://localhost:3000/reset-password/${token}` }
    }
    const made = async (ask: { token: string }) =>
      context.internalAdapter.createVerificationValue({ identifier: `reset-password:${ask.token}`, value: w.userId, expiresAt: new Date(Date.now() + 3_600_000) })
    const stands = async (ask: { token: string }) =>
      (await db.select().from(verifications).where(eq(verifications.identifier, `reset-password:${ask.token}`))).length
    const send = context.options.emailAndPassword!.sendResetPassword!
    const before = await asked()
    await w.correct(address())
    await made(before)
    await send(before as never)
    expect(await stands(before)).toBe(0)
    const after = await asked()
    await made(after)
    await send(after as never)
    expect(await stands(after)).toBe(1)
  })

  it(`waits for a sign-in under way`, async () => {
    const w = await world()
    let go!: () => void
    const held = new Promise<void>((resolve) => (go = resolve))
    let started!: (pid: number) => void
    const inserted = new Promise<number>((resolve) => (started = resolve))
    const signingIn = db.transaction(async (tx) => {
      const pid = Number((await tx.execute(sql`SELECT pg_backend_pid() AS pid`)).rows[0]!.pid)
      const id = randomBytes(12).toString(`hex`)
      await tx.execute(sql`INSERT INTO auth_sessions (id, user_id, token, expires_at, created_at, updated_at) VALUES (${id}, ${w.userId}, ${id}, now() + interval '1 day', now(), now())`)
      started(pid)
      await held
    })
    const pid = await inserted
    const correcting = w.correct(address()).then(
      () => `corrected`,
      (e: Error) => e.message
    )
    try {
      await expect
        .poll(async () => Number((await db.execute(sql`SELECT count(*) AS n FROM pg_stat_activity WHERE ${pid}::int = ANY(pg_blocking_pids(pid))`)).rows[0]!.n), { timeout: 4000 })
        .toBeGreaterThan(0)
    } finally {
      go()
    }
    await signingIn
    expect(await correcting).toBe(JOINED.message)
    expect(await w.emailNow()).toBe(w.email)
  })
})
