// The first proof that a person has the mailbox of an account whose address
// nobody confirmed yet: a sign-in with a mailed code, or a reset by the mailed
// link. Whatever the account collected before that proof ends with it, passkeys
// and linked logins too: they belong to whoever registered, not to the mailbox.
// Better Auth itself drops only the linked logins and the sign-ins, and only
// for the code. The verification link proves nothing about who registered, and
// changes nothing here.
import { APIError } from "better-auth/api"
import { and, eq, isNotNull, ne, notExists, sql } from "drizzle-orm"
import type { db as Database } from "@/db/connection"
import { accounts, authSessions, passkeys, users } from "@/db/auth-schema"
import { accessEnds } from "@/db/schema"
import { restart } from "@/lib/auth/access-ends"
import { maybePromoteNewUser } from "@/lib/bootstrap-cloud"

type Db = typeof Database

const WITH_CODE = `/sign-in/email-otp`

/** The ways in from before the proof. `keepPassword` = it was just set by it.
 *  True = there were some. */
async function dropWaysIn(db: Db, userId: string, keepPassword: boolean): Promise<boolean> {
  return db.transaction(async (tx) => {
    const keys = await tx.delete(passkeys).where(eq(passkeys.userId, userId)).returning({ id: passkeys.id })
    const logins = await tx
      .delete(accounts)
      .where(and(eq(accounts.userId, userId), keepPassword ? ne(accounts.providerId, `credential`) : undefined))
      .returning({ id: accounts.id })
    return keys.length + logins.length > 0
  })
}

const ROUNDS = 5

/** Drops the ways in and ends what stands, until an end came after the last
 *  way in: one made between the two would stay, and could sign in again. */
async function startAfresh(db: Db, userId: string, keepPassword: boolean, end: () => Promise<void>): Promise<void> {
  await dropWaysIn(db, userId, keepPassword)
  for (let round = 0; round < ROUNDS; round++) {
    await end()
    if (!(await dropWaysIn(db, userId, keepPassword))) return
  }
  throw new Error(`ways in keep coming`)
}

const notProven = () => new APIError(`UNAUTHORIZED`, { message: `Couldn't sign you in. Request a new code.` })

type HookCtx = { path?: string; headers?: Headers; body?: unknown } | null | undefined

/** The auth config's `databaseHooks.user.update.before`: runs before the
 *  address counts as confirmed, so a failure leaves it unconfirmed and the
 *  next proof does it all again. */
export async function beforeFirstProof(db: Db, data: { emailVerified?: unknown }, ctx: HookCtx): Promise<void> {
  if (data.emailVerified !== true || ctx?.path !== WITH_CODE) return
  const email = (ctx.body as { email?: unknown } | undefined)?.email
  if (typeof email !== `string`) return
  const [user] = await db.select({ id: users.id, proven: users.emailVerified }).from(users).where(eq(users.email, email.toLowerCase())).limit(1)
  // The address moved since the endpoint looked.
  if (!user) throw notProven()
  if (user.proven) return
  const { endAccess } = await import(`@/lib/auth/end-access`)
  await startAfresh(db, user.id, false, () => endAccess(db, user.id))
  // The proof itself came after what it ended.
  restart(ctx)
}

/** `databaseHooks.session.create.after`: a code signs in only to a confirmed
 *  account that still has the address it went to. */
export async function assertProven(db: Db, session: { id: string; userId: string }, ctx: HookCtx): Promise<void> {
  if (ctx?.path !== WITH_CODE) return
  const email = (ctx.body as { email?: unknown } | undefined)?.email
  const [user] = await db.select({ email: users.email, proven: users.emailVerified }).from(users).where(eq(users.id, session.userId)).limit(1)
  if (user?.proven && typeof email === `string` && user.email === email.toLowerCase()) return
  await db.delete(authSessions).where(eq(authSessions.id, session.id))
  throw notProven()
}

/** `onPasswordReset`. `end` = `endAccessNow`: never fails, what could not end
 *  stays due. The address counts as confirmed only when nothing is. */
export async function resetProof(db: Db, user: { id: string; email: string; emailVerified: boolean }, end: () => Promise<void>): Promise<void> {
  if (user.emailVerified) return end()
  try {
    await startAfresh(db, user.id, true, end)
  } catch (err) {
    console.error(`[first-proof] ways in stay, the address is not confirmed:`, err)
    return end()
  }
  try {
    // Only the address the link went to.
    const confirmed = await db
      .update(users)
      .set({ emailVerified: true, updatedAt: new Date() })
      .where(
        and(
          eq(users.id, user.id),
          eq(users.email, user.email),
          notExists(db.select({ one: sql`1` }).from(accessEnds).where(and(eq(accessEnds.userId, user.id), isNotNull(accessEnds.dueAt))))
        )
      )
      .returning({ id: users.id })
    if (confirmed.length > 0) await maybePromoteNewUser(user.id, user.email, true)
  } catch (err) {
    console.error(`[first-proof] the address is not confirmed:`, err)
  }
}
