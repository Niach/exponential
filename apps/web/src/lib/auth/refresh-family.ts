// The answer to a replayed refresh token (RFC 9700 §4.14) is deleting its token
// family. A family here is one sign-in: the tokens issued from the same
// authorization code, across every rotation. oauth-provider filters by client
// and user; this adds the code, which it stores on every token.
import { eq } from "drizzle-orm"
import { tryGetCurrentAuthEndpointContext } from "@better-auth/core/context"
import { oauthRefreshTokens } from "@/db/auth-schema"
import { db } from "@/db/connection"
import { hashOAuthToken } from "./oauth-token-hash"

const MODEL = `oauthRefreshToken`

type Where = { field: string; value?: unknown; operator?: string; connector?: string }
type Adapter = Record<string, unknown>

/** The provider's family filter: client + user and nothing else. */
export function isPairFilter(where: Where[] | undefined): boolean {
  return where?.length === 2 && [`clientId`, `userId`].every((field) => where.some((w) => w.field === field && (w.operator ?? `eq`) === `eq`))
}

/** The refresh token the current request presents (`/oauth2/token`,
 *  `/oauth2/revoke`). */
function presentedToken(): string | null {
  const body = tryGetCurrentAuthEndpointContext()?.body as Record<string, unknown> | undefined
  const token = body?.refresh_token ?? body?.token
  return typeof token === `string` ? token : null
}

/** The filter of the presented token's own family. A request that presents
 *  none we know matches nothing. */
async function familyOf(where: Where[]): Promise<Where[]> {
  const token = presentedToken()
  const [row] = token
    ? await db
        .select({ id: oauthRefreshTokens.id, codeId: oauthRefreshTokens.authorizationCodeId })
        .from(oauthRefreshTokens)
        .where(eq(oauthRefreshTokens.token, hashOAuthToken(token)))
        .limit(1)
    : []
  return [...where, row?.codeId ? { field: `authorizationCodeId`, value: row.codeId } : { field: `id`, value: row?.id ?? `` }]
}

function wrapAdapter<A extends Adapter>(adapter: A): A {
  const narrowed = (name: string) => async (arg: { model: string; where?: Where[] }) => {
    const run = adapter[name] as (arg: unknown) => Promise<unknown>
    return run.call(adapter, arg.model === MODEL && isPairFilter(arg.where) ? { ...arg, where: await familyOf(arg.where!) } : arg)
  }
  const overrides: Record<string, unknown> = { findMany: narrowed(`findMany`), deleteMany: narrowed(`deleteMany`) }
  if (typeof adapter.transaction === `function`) {
    const transaction = adapter.transaction as (cb: (tx: Adapter) => Promise<unknown>) => Promise<unknown>
    overrides.transaction = (cb: (tx: Adapter) => Promise<unknown>) => transaction.call(adapter, (tx: Adapter) => cb(wrapAdapter(tx)))
  }
  return new Proxy(adapter, {
    get(target, prop, receiver) {
      return typeof prop === `string` && prop in overrides ? overrides[prop] : Reflect.get(target, prop, receiver)
    },
  })
}

/** Wrap a better-auth adapter factory (`drizzleAdapter(db, …)`). */
export function withRefreshFamilies<F extends (...args: never[]) => object>(adapterFactory: F): F {
  return ((...args: Parameters<F>) => wrapAdapter(adapterFactory(...args) as Adapter)) as F
}
