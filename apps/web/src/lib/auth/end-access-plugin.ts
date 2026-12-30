// The auth endpoints' way into lib/auth/end-access.ts. Loaded on use: it
// reaches modules that import the auth config.
import type { BetterAuthPlugin } from "better-auth"
import { APIError, createAuthMiddleware, getOAuthState } from "better-auth/api"
import { and, eq, gte } from "drizzle-orm"
import type { db as Database } from "@/db/connection"
import { accounts, apikeys, authSessions, passkeys } from "@/db/auth-schema"
import { endedSince, markAccessEndDue, noteStart, refusedAsEnded, startOf } from "@/lib/auth/access-ends"

type Db = typeof Database

/** Never fails the request: the password is written, and what could not end
 *  now stays due (end-access-retry.ts). */
export async function endAccessNow(db: Db, userId: string, keepSignInId: string | null = null): Promise<void> {
  const { endAccess } = await import(`@/lib/auth/end-access`)
  for (const wait of [0, 300, 1500]) {
    try {
      if (wait) await new Promise((done) => setTimeout(done, wait))
      return await endAccess(db, userId, keepSignInId)
    } catch (err) {
      console.error(`[end-access] not all ended, will retry:`, err)
    }
  }
  await markAccessEndDue(db, userId, keepSignInId).catch((err) => console.error(`[end-access] mark failed:`, err))
}

/** What was just made stays only when no end is known to have come between. */
async function unlessEnded(db: Db, userId: string, since: number | undefined, takeBack: () => Promise<unknown>): Promise<void> {
  try {
    if (!(await endedSince(db, userId, since))) return
  } catch (err) {
    await takeBack()
    throw err
  }
  await takeBack()
  throw refusedAsEnded()
}

const OAUTH_STATE_MS = 10 * 60_000

/** The auth config's `databaseHooks.account.create.after`: a login that a
 *  request from before the end links is taken back. */
export async function assertLinkStands(db: Db, account: { id: string; userId: string }, ctx: { path?: string; headers?: Headers } | null | undefined): Promise<void> {
  let since = startOf(ctx)
  if (ctx?.path?.startsWith(`/callback/`)) {
    // The link was asked for when its state was made.
    const state = await getOAuthState().catch(() => null)
    if (state?.link && typeof state.expiresAt === `number`) since = state.expiresAt - OAUTH_STATE_MS
  }
  await unlessEnded(db, account.userId, since, () => db.delete(accounts).where(eq(accounts.id, account.id)))
}

/** A session made by a request from before the end is taken back. */
export async function assertSignInStands(db: Db, session: { id: string; userId: string }, since: number | undefined): Promise<void> {
  await unlessEnded(db, session.userId, since, () => db.delete(authSessions).where(eq(authSessions.id, session.id)))
}

const ENDS_OTHERS = new Set([`/change-password`, `/revoke-sessions`, `/revoke-other-sessions`])

/** Beside what Better Auth does on these paths. */
export function endAccessPlugin(db: Db): BetterAuthPlugin {
  return {
    id: `end-access`,
    hooks: {
      before: [{ matcher: () => true, handler: createAuthMiddleware(async (ctx) => noteStart(ctx)) }],
      after: [
        {
          matcher: (ctx) =>
            ENDS_OTHERS.has(ctx.path ?? ``) &&
            (ctx.path !== `/change-password` || (ctx.body as { revokeOtherSessions?: unknown } | undefined)?.revokeOtherSessions === true),
          handler: createAuthMiddleware(async (ctx) => {
            if (ctx.context.returned instanceof APIError) return
            // Whom the endpoint acted for, a cookie or a bearer.
            const who = ctx.context.session
            if (!who) throw new APIError(`INTERNAL_SERVER_ERROR`, { message: `Couldn't end the other sign-ins. Try again.` })
            const keep =
              ctx.path === `/revoke-sessions` ? null : ctx.path === `/change-password` ? (ctx.context.newSession?.session.id ?? null) : who.session.id
            await endAccessNow(db, who.user.id, keep)
          }),
        },
        {
          matcher: (ctx) => ctx.path === `/api-key/create`,
          handler: createAuthMiddleware(async (ctx) => {
            const made = ctx.context.returned as { id?: unknown; referenceId?: unknown } | undefined
            if (made instanceof APIError || typeof made?.id !== `string` || typeof made.referenceId !== `string`) return
            const id = made.id
            await unlessEnded(db, made.referenceId, startOf(ctx), () => db.delete(apikeys).where(eq(apikeys.id, id)))
          }),
        },
        {
          // Refused too: the passkey is stored before the session it may make.
          matcher: (ctx) => ctx.path === `/passkey/verify-registration`,
          handler: createAuthMiddleware(async (ctx) => {
            const since = startOf(ctx)
            const userId = (ctx.context.returned as { userId?: unknown } | undefined)?.userId ?? ctx.context.session?.user.id
            if (typeof userId !== `string` || since === undefined) return
            await unlessEnded(db, userId, since, () => db.delete(passkeys).where(and(eq(passkeys.userId, userId), gte(passkeys.createdAt, new Date(since)))))
          }),
        },
        {
          // Its state would be younger than the end.
          matcher: (ctx) => ctx.path === `/link-social`,
          handler: createAuthMiddleware(async (ctx) => {
            const userId = ctx.context.session?.user.id
            if (userId && !(ctx.context.returned instanceof APIError)) await unlessEnded(db, userId, startOf(ctx), async () => {})
          }),
        },
      ],
    },
  }
}
