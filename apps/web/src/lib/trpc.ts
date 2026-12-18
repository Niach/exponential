import { initTRPC, TRPCError } from "@trpc/server"
import { captureException, getIsolationScope, startSpan } from "@sentry/core"
import { auth } from "@/lib/auth"
import { db } from "@/db/connection"
import { sql } from "drizzle-orm"
import { assertAdmin } from "@/lib/admin"
import { SCOPED_API_KEY_MESSAGE } from "@/lib/auth/api-key-kind"
import { assertCredentialStands } from "@/lib/auth/sign-in-row"

import { runInSpace, type SpaceGrant } from "@/lib/spaces/context"
import { appOrigin, runWithEventOrigin } from "@/lib/event-origin-scope"

export type Context = {
  session: Awaited<ReturnType<typeof auth.api.getSession>>
  db: typeof db
  request: Request
  // Set only by the MCP server's synthetic context (EXP-494): the mutation
  // was driven by an agent over an MCP credential, whose key owner may be a
  // proxy identity (a shared CLI server daemon acts with its OWNER's key
  // while the session belongs to the requester, EXP-432). PR notification
  // attribution gates its host→requester swap on this; HTTP contexts leave
  // it undefined.
  viaMcp?: true
  /** Set only by `buildServerActorContext`: the server acting for a person. */
  serverActor?: true
  // #VAPP-186: the app whose MCP tool drives this call (the apps broker's
  // in-process run, lib/emcp/via-app.ts); writes attribute "via <app>".
  viaAppId?: string
  // #EXP-2888: the request is signed with the member's sign-in (a cookie
  // or an app's bearer; no API key presented). Set by the HTTP context only.
  signIn?: true
  // FEED-76: the request carried a SCOPED personal `expu_` key — an MCP-only
  // credential, so `session` is null here; set by the HTTP context so the
  // 401 can say why instead of looking like a dead key.
  scopedKey?: true
  // #EXP-2161: the request carried a member space's own key
  // (member-space.json, THE CREDENTIAL): only its `procedures`, inside its
  // teams and sessions (`spaceGate`).
  space?: SpaceGrant
}

const t = initTRPC.context<Context>().create()

export const router = t.router
export const middleware = t.middleware

// #LOGS-2: every procedure is a span (`trpc/<path>`, inputs never attached)
// and an UNEXPECTED error it throws is reported — a TRPCError the procedure
// chose (UNAUTHORIZED, NOT_FOUND, BAD_REQUEST …) is an answer, not a fault.
// The request's diagnostics user is the caller's id only. A no-op while
// diagnostics are off.
export function isReportableTrpcError(error: unknown): boolean {
  return !(error instanceof TRPCError) || error.code === `INTERNAL_SERVER_ERROR`
}

const observed = t.middleware(async ({ ctx, path, type, next }) => {
  const userId = ctx.session?.user?.id
  if (userId) getIsolationScope().setUser({ id: userId })
  return startSpan(
    {
      name: `trpc/${path}`,
      op: `rpc`,
      attributes: { "rpc.system": `trpc`, "trpc.procedure_type": type },
    },
    async () => {
      const result = await next()
      if (!result.ok && isReportableTrpcError(result.error)) {
        captureException(result.error.cause ?? result.error)
      }
      return result
    }
  )
})

// #EXP-2161: the ONE gate of a member space's key, in front of every
// procedure (public and admin ones too).
const spaceGate = t.middleware(async ({ ctx, path, getRawInput, next }) => {
  if (!ctx.space) return next()
  const space = ctx.space
  const { assertSpaceCall } = await import(`@/lib/spaces/gate`)
  await assertSpaceCall(ctx.db, space, path, await getRawInput(), ctx.request)
  return runInSpace(space, () => next())
})

// #EXP-2677: a call an app binding drives stamps `app:<id>` on the events
// its writes emit (events.origin, echo suppression).
const eventOrigin = t.middleware(({ ctx, next }) =>
  runWithEventOrigin(ctx.viaAppId ? appOrigin(ctx.viaAppId) : null, () => next())
)

export const procedure = t.procedure.use(observed).use(spaceGate).use(eventOrigin)

export const isAuthed = middleware(async ({ ctx, next }) => {
  if (!ctx.session?.user) {
    throw new TRPCError({
      code: `UNAUTHORIZED`,
      ...(ctx.scopedKey ? { message: SCOPED_API_KEY_MESSAGE } : {}),
    })
  }
  return next({
    ctx: {
      ...ctx,
      session: ctx.session,
    },
  })
})

export const authedProcedure = procedure.use(isAuthed)

// For every mutation that gives lasting access (a key, a link, a grant, a
// connection, a role): the caller's sign-in is read from its row, never from
// a cache. An MCP tool's credential was resolved by its request (at most
// 30 s old); a server actor has none.
export const credentialStands = middleware(async ({ ctx, next }) => {
  if (!ctx.viaMcp && !ctx.serverActor) await assertCredentialStands(ctx.session ?? {})
  return next()
})

export const standingProcedure = authedProcedure.use(credentialStands)

// Public procedure — no auth required. `ctx.session` may be null. Use sparingly,
// for endpoints that must serve both anonymous and authed callers (e.g., the
// public-team route guard).
export const publicProcedure = procedure

export const isAdmin = middleware(async ({ ctx, next }) => {
  if (!ctx.session?.user) {
    throw new TRPCError({ code: `UNAUTHORIZED` })
  }
  await assertAdmin(ctx.session.user.id)
  return next({
    ctx: {
      ...ctx,
      session: ctx.session,
    },
  })
})

export const adminProcedure = procedure.use(isAdmin)

// Helper function to generate transaction ID for Electric sync
export async function generateTxId(
  tx: Parameters<
    // eslint-disable-next-line quotes
    Parameters<typeof import("@/db/connection").db.transaction>[0]
  >[0]
): Promise<number> {
  // The ::xid cast strips off the epoch, giving you the raw 32-bit value
  // that matches what PostgreSQL sends in logical replication streams
  // (and then exposed through Electric which we'll match against
  // in the client).
  const result = await tx.execute(
    sql`SELECT pg_current_xact_id()::xid::text as txid`
  )
  const txid = result.rows[0]?.txid

  if (txid === undefined) {
    throw new Error(`Failed to get transaction ID`)
  }

  return parseInt(txid as string, 10)
}
