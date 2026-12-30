// `access_ends`, one row per person whose access was ended
// (lib/auth/end-access.ts).
// - `ended_at`: what a request that started before it signs in, links or
//   makes is taken back (`endedSince`).
// - `due_at`: written BEFORE the new password, cleared when everything has
//   ended. One that stays is ended by the retry (end-access-retry.ts).
// A leaf: the auth config imports it.
import { APIError } from "better-auth/api"
import { tryGetCurrentAuthEndpointContext } from "@better-auth/core/context"
import { and, eq, sql } from "drizzle-orm"
import type { db as Database } from "@/db/connection"
import { accounts, authSessions } from "@/db/auth-schema"
import { accessEnds } from "@/db/schema"
import type { Tx } from "@/lib/sessions/tx"

type Db = typeof Database

/** One end or removal per person at a time: ending access, `devices.remove`. */
export async function lockRemovals(tx: Tx, userId: string): Promise<void> {
  await tx.execute(sql`SELECT pg_advisory_xact_lock(hashtext(${`device-removals:${userId}`}))`)
}

/** Its time; always later than the one before. An outstanding "end
 *  everything" is never weakened to "all but one". */
async function markDueInTx(tx: Tx, userId: string, keepSignInId: string | null): Promise<Date> {
  const [row] = await tx
    .insert(accessEnds)
    .values({ userId, dueAt: new Date(), keepSignInId })
    .onConflictDoUpdate({
      target: accessEnds.userId,
      set: {
        dueAt: sql`GREATEST(excluded.due_at, ${accessEnds.dueAt} + interval '1 millisecond')`,
        keepSignInId: sql`CASE WHEN ${accessEnds.dueAt} IS NOT NULL AND ${accessEnds.keepSignInId} IS NULL THEN NULL ELSE excluded.keep_sign_in_id END`,
      },
    })
    .returning({ at: accessEnds.dueAt })
  return row!.at!
}

/** Waits for an end or a guarded write that is running, so neither misses it. */
export async function markAccessEndDue(db: Db, userId: string, keepSignInId: string | null = null): Promise<void> {
  await db.transaction(async (tx) => {
    await lockRemovals(tx, userId)
    await markDueInTx(tx, userId, keepSignInId)
  })
}

export async function noteAccessEndedInTx(tx: Tx, userId: string, now: Date): Promise<void> {
  const ended = { endedAt: now, dueAt: null, keepSignInId: null }
  await tx.insert(accessEnds).values({ userId, ...ended }).onConflictDoUpdate({ target: accessEnds.userId, set: ended })
}

/** The plain read, for a request or stream that goes on: nothing was made. */
export async function hasEndedSince(db: Pick<Db, `select`>, userId: string, since: number): Promise<boolean> {
  const [row] = await db.select({ at: accessEnds.endedAt }).from(accessEnds).where(eq(accessEnds.userId, userId)).limit(1)
  return Boolean(row?.at && row.at.getTime() >= since)
}

/** Whether the person's access ended after `since`. Waits for an end that is
 *  running: call it once your own row is committed, then either that end saw
 *  the row or this says true. `signInId` = the sign-in that asked: a request
 *  that began while an end ran is younger than that end, but its sign-in is gone. */
export async function endedSince(db: Db, userId: string, since: number | undefined, signInId?: string): Promise<boolean> {
  if (since === undefined) return false
  return db.transaction(async (tx) => {
    await lockRemovals(tx, userId)
    if (await hasEndedSince(tx, userId, since)) return true
    if (!signInId) return false
    return (await tx.select({ id: authSessions.id }).from(authSessions).where(eq(authSessions.id, signInId)).limit(1)).length === 0
  })
}

export const refusedAsEnded = () => new APIError(`UNAUTHORIZED`, { message: `You were signed out. Sign in again.` })

const started = new WeakMap<Headers, number>()
type RequestCtx = { headers?: Headers } | null | undefined
/** When the auth request began (noted before every other hook, `askNameBeforeHook`). */
export const noteStart = (ctx: RequestCtx): void => void (ctx?.headers && !started.has(ctx.headers) && started.set(ctx.headers, Date.now()))
/** This request ended the access itself, and what it makes next stands. */
export const restart = (ctx: RequestCtx): void => void (ctx?.headers && started.set(ctx.headers, Date.now() + 1))
export const startOf = (ctx: RequestCtx): number | undefined => (ctx?.headers ? started.get(ctx.headers) : undefined)

const RESETS = new Set([`/reset-password`, `/email-otp/reset-password`])
/** Writes of the account itself that a request from before an end must not
 *  finish: `account` (a password), `user` (the email). */
const CHANGE_EMAIL = `/email-otp/change-email`
const GUARDED = { "/change-password": `account`, "/set-password": `account`, [CHANGE_EMAIL]: `user` } as const

type Write = { model: string; where?: { field: string; value?: unknown }[]; update?: Record<string, unknown>; data?: Record<string, unknown> }
type Adapter = Record<string, unknown>

/** Whose row a write is for. Better Auth names an account by its user or by its id. */
async function ownerOf(db: Db, arg: Write): Promise<string | null> {
  const named = (field: string) => arg.where?.find((clause) => clause.field === field)?.value
  const id = named(`id`)
  if (arg.model === `user`) return typeof id === `string` ? id : null
  const userId = arg.data?.userId ?? named(`userId`)
  if (typeof userId === `string`) return userId
  if (typeof id !== `string`) return null
  const [row] = await db.select({ userId: accounts.userId }).from(accounts).where(eq(accounts.id, id)).limit(1)
  return row?.userId ?? null
}

type Row = typeof accessEnds.$inferSelect | undefined

/** Refuses when an end, or the mark of one that is not `mine`, came after `since`. */
function assertNotOvertaken(row: Row, since: number | undefined, mine?: Date): void {
  if (since === undefined) return
  const due = row?.dueAt && row.dueAt.getTime() !== mine?.getTime() ? row.dueAt : null
  if ([row?.endedAt, due].some((at) => at && at.getTime() >= since)) throw refusedAsEnded()
}

const rowOf = async (db: Pick<Db, `select`>, userId: string): Promise<Row> =>
  (await db.select().from(accessEnds).where(eq(accessEnds.userId, userId)).limit(1))[0]

type AuthCtx = { path?: string; headers?: Headers; body?: { revokeOtherSessions?: unknown }; context?: { session?: { session?: { id?: string } } | null } }
const authCtx = () => (tryGetCurrentAuthEndpointContext() ?? {}) as AuthCtx

/** `write` runs on the adapter it is given. Never two connections at once: a
 *  request that waits for one while it holds the lock would stop everybody. */
async function guardedWrite(db: Db, arg: Write, write: (on: Tx | null) => Promise<unknown>): Promise<unknown> {
  const values = arg.update ?? arg.data
  const secret = arg.model === `account` ? values?.password : arg.model === `user` ? values?.email : undefined
  if (typeof secret !== `string`) return write(null)
  const ctx = authCtx()
  const path = ctx.path ?? ``
  const reset = RESETS.has(path) && arg.model === `account`
  if (!reset && GUARDED[path as keyof typeof GUARDED] !== arg.model) return write(null)
  const userId = await ownerOf(db, arg)
  // Never a password without its mark.
  if (!userId) throw new APIError(`INTERNAL_SERVER_ERROR`, { message: `Couldn't save. Try again.` })
  if (reset) {
    await markAccessEndDue(db, userId)
    return write(null)
  }
  const since = startOf(ctx)
  let mark: { at: Date; before: Row } | null = null
  if (path === CHANGE_EMAIL || (path === `/change-password` && ctx.body?.revokeOtherSessions === true)) {
    // The sign-in that changes the email stays; a new password makes a new one.
    const keep = path === CHANGE_EMAIL ? (ctx.context?.session?.session?.id ?? null) : null
    // Committed by itself: it stands before the password or the email does.
    mark = await db.transaction(async (tx) => {
      await lockRemovals(tx, userId)
      const row = await rowOf(tx, userId)
      assertNotOvertaken(row, since)
      return { at: await markDueInTx(tx, userId, keep), before: row }
    })
  }
  try {
    // An end, and the mark before one, wait for this write or are seen here.
    return await db.transaction(async (tx) => {
      await lockRemovals(tx, userId)
      assertNotOvertaken(await rowOf(tx, userId), since, mark?.at)
      return write(tx)
    })
  } catch (err) {
    // Nothing was written: nothing is due for it. An end that was due before
    // still is, and keeps whom it kept.
    if (mark) {
      const set = mark.before?.dueAt ? { keepSignInId: mark.before.keepSignInId } : { dueAt: null, keepSignInId: null }
      await db.update(accessEnds).set(set).where(and(eq(accessEnds.userId, userId), eq(accessEnds.dueAt, mark.at)))
    }
    throw err
  }
}

/** `/change-password` ends the other sessions before it writes: not for a
 *  request that will be refused. */
async function beforeSessionsGo(db: Db, arg: Write): Promise<void> {
  const ctx = authCtx()
  const userId = arg.where?.find((clause) => clause.field === `userId`)?.value
  if (arg.model !== `session` || ctx.path !== `/change-password` || typeof userId !== `string`) return
  assertNotOvertaken(await rowOf(db, userId), startOf(ctx))
}

function wrapAdapter(db: Db, adapter: Adapter, on: (tx: Tx) => Adapter): Adapter {
  const run = (of: Adapter, name: string, arg: Write) => (of[name] as (arg: Write) => Promise<unknown>).call(of, arg)
  const guarded = (name: string) => (arg: Write) => guardedWrite(db, arg, (tx) => run(tx ? on(tx) : adapter, name, arg))
  const overrides: Adapter = {
    create: guarded(`create`),
    update: guarded(`update`),
    updateMany: guarded(`updateMany`),
    deleteMany: async (arg: Write) => {
      await beforeSessionsGo(db, arg)
      return run(adapter, `deleteMany`, arg)
    },
  }
  // Better Auth resets and changes a password inside one.
  if (typeof adapter.transaction === `function`) {
    const transaction = adapter.transaction as (cb: (tx: Adapter) => Promise<unknown>) => Promise<unknown>
    overrides.transaction = (cb: (tx: Adapter) => Promise<unknown>) => transaction.call(adapter, (tx: Adapter) => cb(wrapAdapter(db, tx, on)))
  }
  return new Proxy(adapter, {
    get: (target, prop, receiver) => (typeof prop === `string` && prop in overrides ? overrides[prop] : Reflect.get(target, prop, receiver)),
  })
}

/** Wrap a better-auth adapter factory, given per connection
 *  (`(on) => drizzleAdapter(on, …)`): a password that ends the rest is never
 *  written without its mark, nor by a request that an end overtook. */
export function withAccessEnds<F extends (...args: never[]) => object>(db: Db, factoryOn: (on: Db) => F): F {
  const factory = factoryOn(db)
  return ((...args: Parameters<F>) => wrapAdapter(db, factory(...args) as Adapter, (tx) => factoryOn(tx as unknown as Db)(...args) as Adapter)) as F
}
