// Which passkey or linked login a sign-in was made with
// (`auth_sessions.signed_in_with`: `passkey:<passkeys.id>` or
// `provider:<accounts.provider_id>`; null = a password, a mailed code, or a
// sign-in from before this was kept). What such a sign-in lets in carries it
// on: an install link, an approved device code, an MCP connection, and the
// sign-ins made from those. Removing the passkey or the login ends them all,
// with the keys and installs they made, but the sign-in that removes it and
// its own keys.
import type { BetterAuthPlugin } from "better-auth"
import { tryGetCurrentAuthEndpointContext } from "@better-auth/core/context"
import { APIError, createAuthMiddleware } from "better-auth/api"
import { and, eq, ne, sql } from "drizzle-orm"
import type { db as Database } from "@/db/connection"
import { accounts, apikeys, authSessions, deviceCodes, passkeys } from "@/db/auth-schema"
import { cliInstallTokens, mcpSignIns } from "@/db/schema"
import { lockRemovals, refusedAsEnded } from "@/lib/auth/access-ends"
import type { Tx } from "@/lib/sessions/tx"

type Db = typeof Database
export type SignInWay = `passkey:${string}` | `provider:${string}`
export const passkeyWay = (id: string): SignInWay => `passkey:${id}`
export const providerWay = (providerId: string): SignInWay => `provider:${providerId}`

type AuthCtx = { path?: string; body?: unknown; params?: unknown; headers?: Headers; context?: { session?: { session: { id: string } } | null } } | null | undefined

/** A device code's own way, read as the code is spent. */
const fromCode = new WeakMap<Headers, string | null>()

/** What the request that creates a session signs in with. */
export async function wayOfRequest(db: Db, ctx: AuthCtx): Promise<string | null> {
  const body = (ctx?.body ?? {}) as { provider?: unknown; response?: { id?: unknown } }
  if (ctx?.path === `/passkey/verify-authentication` && typeof body.response?.id === `string`) {
    const [row] = await db.select({ id: passkeys.id }).from(passkeys).where(eq(passkeys.credentialID, body.response.id)).limit(1)
    // Verified a moment ago, removed since.
    if (!row) throw refusedAsEnded()
    return passkeyWay(row.id)
  }
  // The new passkey vouches for nobody: the sign-in that adds it does.
  if (ctx?.path === `/passkey/verify-registration`) {
    const signInId = ctx.context?.session?.session.id
    if (!signInId) throw refusedAsEnded()
    return wayOfSignIn(db, signInId)
  }
  if (ctx?.path === `/sign-in/social` && typeof body.provider === `string`) return providerWay(body.provider)
  if (ctx?.path?.startsWith(`/callback/`)) {
    const id = (ctx.params as { id?: unknown } | undefined)?.id ?? ctx.path.split(`/`).pop()
    return typeof id === `string` && id && !id.startsWith(`:`) ? providerWay(id) : null
  }
  if (ctx?.path === `/device/token` && ctx.headers) return fromCode.get(ctx.headers) ?? null
  return null
}

/** A session made beside a new passkey goes if the sign-in that asked did. */
export async function assertAskerStands(db: Db, session: { id: string; userId: string }, ctx: AuthCtx): Promise<void> {
  if (ctx?.path !== `/passkey/verify-registration`) return
  const asker = ctx.context?.session?.session.id
  if (asker && (await signInStandsNow(db, session.userId, asker))) return
  await db.delete(authSessions).where(eq(authSessions.id, session.id))
  throw refusedAsEnded()
}

/** A session made while its passkey or login was being removed ends too:
 *  waits for that removal, which either saw the session or left no way. */
export async function assertWayStands(db: Db, session: { id: string; userId: string; signedInWith?: string | null }): Promise<void> {
  const { userId, signedInWith: way } = session
  if (!way) return
  const id = way.slice(way.indexOf(`:`) + 1)
  const stands = await db.transaction(async (tx) => {
    await lockRemovals(tx, userId)
    const rows = way.startsWith(`passkey:`)
      ? await tx.select({ id: passkeys.id }).from(passkeys).where(and(eq(passkeys.userId, userId), eq(passkeys.id, id))).limit(1)
      : await tx.select({ id: accounts.id }).from(accounts).where(and(eq(accounts.userId, userId), eq(accounts.providerId, id))).limit(1)
    return rows.length > 0
  })
  if (stands) return
  await db.delete(authSessions).where(eq(authSessions.id, session.id))
  throw refusedAsEnded()
}

/** The way of a sign-in (a session, or a computer's API key), for what it
 *  lets in. */
export async function wayOfSignIn(db: Pick<Db | Tx, `select`>, signInId: string): Promise<string | null> {
  const [session] = await db.select({ way: authSessions.signedInWith }).from(authSessions).where(eq(authSessions.id, signInId)).limit(1)
  if (session) return session.way
  const [key] = await db.select({ way: apikeys.signedInWith }).from(apikeys).where(eq(apikeys.id, signInId)).limit(1)
  return key?.way ?? null
}

/** Whether a session or key is still there. */
export async function signInStands(db: Pick<Db | Tx, `select`>, signInId: string): Promise<boolean> {
  const [session] = await db.select({ id: authSessions.id }).from(authSessions).where(eq(authSessions.id, signInId)).limit(1)
  if (session) return true
  return (await db.select({ id: apikeys.id }).from(apikeys).where(eq(apikeys.id, signInId)).limit(1)).length > 0
}

/** The same, once a removal that is running is through: call it when your own
 *  row is committed, then either that removal saw the row or this says false. */
export async function signInStandsNow(db: Db, userId: string, signInId: string): Promise<boolean> {
  return db.transaction(async (tx) => {
    await lockRemovals(tx, userId)
    return signInStands(tx, signInId)
  })
}

/** The passkey or login is gone (its row deleted in `tx` or before): ends
 *  what was signed in with it. */
export async function endWayInTx(tx: Tx, userId: string, way: SignInWay, keepSignInId: string | null): Promise<void> {
  const [{ endSignInsInTx }, { endSignIns, lockSignIns }, { terminateWebhooksInTx }] = await Promise.all([
    import(`@/lib/auth/device-sign-ins`),
    import(`@/lib/emcp/revoke`),
    import(`@/lib/events-webhooks`),
  ])
  await lockRemovals(tx, userId)
  await lockSignIns(tx, userId)
  const ids = await tx
    .select({ id: authSessions.id })
    .from(authSessions)
    .where(and(eq(authSessions.userId, userId), eq(authSessions.signedInWith, way), keepSignInId ? ne(authSessions.id, keepSignInId) : undefined))
  // A key outlives the sign-in that made it.
  const keys = await tx
    .select({ id: apikeys.id })
    .from(apikeys)
    .where(
      and(
        eq(apikeys.referenceId, userId),
        eq(apikeys.signedInWith, way),
        keepSignInId ? sql`${apikeys.mintedBySignInId} IS DISTINCT FROM ${keepSignInId}` : undefined
      )
    )
  await endSignInsInTx(tx, userId, [...ids, ...keys].map((row) => row.id))
  await endSignIns(tx, await tx.select().from(mcpSignIns).where(and(eq(mcpSignIns.userId, userId), eq(mcpSignIns.signedInWith, way))))
  await terminateWebhooksInTx(tx, userId, new Date(), way)
  await tx.delete(cliInstallTokens).where(and(eq(cliInstallTokens.userId, userId), eq(cliInstallTokens.signedInWith, way)))
  await tx.delete(deviceCodes).where(and(eq(deviceCodes.userId, userId), eq(deviceCodes.signedInWith, way)))
}

type Clause = { field: string; value?: unknown }
type Write = { model: string; where?: Clause[]; update?: Record<string, unknown> }
type EndpointCtx = { headers?: Headers; context?: { session?: { session: { id: string }; user: { id: string } } | null } }
const idIn = (where: Clause[] | undefined) => where?.find((clause) => clause.field === `id`)?.value

/** Approves a device code with its approver's way in one write, on a sign-in
 *  that stands: a removal waits for it, or it is refused. */
async function approveCode(db: Db, id: unknown): Promise<unknown> {
  const who = (tryGetCurrentAuthEndpointContext() as EndpointCtx | undefined)?.context?.session
  if (!who || typeof id !== `string`) throw refusedAsEnded()
  const { holdSignInInTx } = await import(`@/lib/auth/device-sign-ins`)
  return db.transaction(async (tx) => {
    if (!(await holdSignInInTx(tx, who.user.id, who.session.id))) throw refusedAsEnded()
    const [row] = await tx
      .update(deviceCodes)
      .set({ status: `approved`, signedInWith: await wayOfSignIn(tx, who.session.id) })
      .where(and(eq(deviceCodes.id, id), eq(deviceCodes.userId, who.user.id), eq(deviceCodes.status, `pending`)))
      .returning()
    if (!row) throw refusedAsEnded()
    return row
  })
}

/** Wrap a better-auth adapter factory: how device codes are approved and spent. */
export function withMarkedCodes<F extends (...args: never[]) => object>(db: Db, adapterFactory: F): F {
  return ((...args: Parameters<F>) => {
    const adapter = adapterFactory(...args) as Record<string, unknown>
    const run = (name: string, arg: Write) => (adapter[name] as (arg: Write) => Promise<unknown>).call(adapter, arg)
    const overrides: Record<string, unknown> = {
      update: (arg: Write) =>
        arg.model === `deviceCode` && arg.update?.status === `approved` ? approveCode(db, idIn(arg.where)) : run(`update`, arg),
      // An approved code has its way; read any earlier, it may not yet.
      consumeOne: async (arg: Write) => {
        const headers = (tryGetCurrentAuthEndpointContext() as EndpointCtx | undefined)?.headers
        const id = idIn(arg.where)
        if (arg.model === `deviceCode` && headers && typeof id === `string`) {
          const [row] = await db.select({ way: deviceCodes.signedInWith }).from(deviceCodes).where(eq(deviceCodes.id, id)).limit(1)
          fromCode.set(headers, row?.way ?? null)
        }
        return run(`consumeOne`, arg)
      },
    }
    return new Proxy(adapter, { get: (target, prop, receiver) => overrides[prop as string] ?? Reflect.get(target, prop, receiver) })
  }) as F
}

const REMOVALS = new Set([`/unlink-account`, `/passkey/delete-passkey`])

/** What a removal names, read before its row goes. */
async function wayOfRemoval(db: Db, ctx: AuthCtx): Promise<{ userId: string; way: SignInWay } | null> {
  const body = (ctx?.body ?? {}) as { id?: unknown; accountId?: unknown }
  if (ctx?.path === `/unlink-account` && typeof body.accountId === `string`) {
    const [row] = await db.select({ userId: accounts.userId, providerId: accounts.providerId }).from(accounts).where(eq(accounts.id, body.accountId)).limit(1)
    return row ? { userId: row.userId, way: providerWay(row.providerId) } : null
  }
  if (ctx?.path === `/passkey/delete-passkey` && typeof body.id === `string`) {
    const [row] = await db.select({ userId: passkeys.userId }).from(passkeys).where(eq(passkeys.id, body.id)).limit(1)
    return row ? { userId: row.userId, way: passkeyWay(body.id) } : null
  }
  return null
}

/** API keys made over HTTP, and the removal endpoints (the apps
 *  mint and remove through tRPC). */
export function signedInWithPlugin(db: Db): BetterAuthPlugin {
  const removing = new WeakMap<Headers, { userId: string; way: SignInWay }>()
  return {
    id: `signed-in-with`,
    hooks: {
      before: [
        {
          matcher: (ctx) => REMOVALS.has(ctx.path ?? ``),
          handler: createAuthMiddleware(async (ctx) => {
            const found = await wayOfRemoval(db, ctx)
            if (found && ctx.headers) removing.set(ctx.headers, found)
          }),
        },
      ],
      after: [
        {
          matcher: (ctx) => ctx.path === `/api-key/create`,
          handler: createAuthMiddleware(async (ctx) => {
            const who = ctx.context.session
            const made = ctx.context.returned as { id?: unknown } | undefined
            if (!who || made instanceof APIError || typeof made?.id !== `string`) return
            const { tieKeyToSignIn } = await import(`@/lib/auth/device-sign-ins`)
            if (await tieKeyToSignIn(db, who.user.id, made.id, who.session.id)) return
            await db.delete(apikeys).where(eq(apikeys.id, made.id))
            throw refusedAsEnded()
          }),
        },
        {
          matcher: (ctx) => REMOVALS.has(ctx.path ?? ``),
          handler: createAuthMiddleware(async (ctx) => {
            const gone = ctx.headers && removing.get(ctx.headers)
            const who = ctx.context.session
            if (!gone || who?.user.id !== gone.userId || ctx.context.returned instanceof APIError) return
            const end = () => db.transaction((tx) => endWayInTx(tx, gone.userId, gone.way, who.session.id))
            // The row is gone: nothing else would end the rest.
            await end().catch(end).catch(end)
            const { invalidateSessionCache } = await import(`@/lib/auth/resolve-bearer`)
            invalidateSessionCache()
            const { relayDisconnect } = await import(`@/lib/steer`)
            void relayDisconnect(gone.userId)
          }),
        },
      ],
    },
  }
}
