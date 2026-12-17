// A sign-in counts while it has its row in `auth_sessions`. A cached session
// cookie asks here (the cookie cache's `version`, lib/auth/index.ts): on
// `/api/auth` every time, elsewhere at most once per sign-in and TTL. Only
// "it stands" is kept; a failed lookup throws and is neither answer.
import { createHash } from "node:crypto"
import { and, eq, gt } from "drizzle-orm"
import { TRPCError } from "@trpc/server"
import { db } from "@/db/connection"
import { apikeys, authSessions } from "@/db/auth-schema"
import { isApiKeyToken } from "@/lib/auth/api-key-kind"
import { authRequest, noteAuthDbFailure } from "@/lib/auth/db-failure-signal"
import { TtlPromiseCache } from "@/lib/ttl-promise-cache"
import { scrubbedError } from "@/lib/auth/auth-log"
import { SIGN_IN_ROW_MARKER } from "@/lib/auth/sign-in-row-marker"

export const COOKIE_CACHE_VERSION = SIGN_IN_ROW_MARKER
export const SIGN_IN_ROW_TTL_MS = 30_000

// Keyed by the sign-in's own token (hashed), never by the person.
const standing = new TtlPromiseCache<boolean>({
  ttlMs: SIGN_IN_ROW_TTL_MS,
  maxEntries: 5_000,
  retain: (stands) => stands,
})

export function clearSignInRows(): void {
  standing.clear()
}

async function readSignInRow(token: string): Promise<boolean> {
  try {
    const [row] = await db
      .select({ id: authSessions.id })
      .from(authSessions)
      .where(and(eq(authSessions.token, token), gt(authSessions.expiresAt, new Date())))
      .limit(1)
    return row !== undefined
  } catch (err) {
    noteAuthDbFailure()
    throw new Error(`The sign-in row could not be read`, { cause: scrubbedError(err) })
  }
}

/** Does the sign-in with this token stand? At most TTL old, except on
 *  `/api/auth`. */
export async function signInStands(token: string | null | undefined): Promise<boolean> {
  if (!token || isApiKeyToken(token)) return false
  if (authRequest.getStore()) return readSignInRow(token)
  return standing.get(createHash(`sha256`).update(token).digest(`base64url`), () => readSignInRow(token))
}

/** The version a cached cookie of this session must carry. */
export async function cookieCacheVersion(session: { token: string }): Promise<string> {
  return (await signInStands(session.token)) ? COOKIE_CACHE_VERSION : `ended`
}

/** For what gives lasting access: the caller's sign-in (or API key) is read
 *  from its row now. Named in the procedure: `standingProcedure`. */
export async function assertCredentialStands(session: { session?: { id?: string; token?: string } | null }): Promise<void> {
  const { id, token } = session.session ?? {}
  let stands = false
  try {
    if (token && isApiKeyToken(token)) {
      stands = !!id && (await db.select({ id: apikeys.id }).from(apikeys).where(eq(apikeys.id, id)).limit(1)).length > 0
    } else if (token) stands = await readSignInRow(token)
  } catch (err) {
    throw new TRPCError({ code: `SERVICE_UNAVAILABLE`, message: `Try again in a moment.`, cause: scrubbedError(err) })
  }
  if (!stands) throw new TRPCError({ code: `UNAUTHORIZED` })
}
