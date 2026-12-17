import { createHash } from "node:crypto"
import { APIError } from "better-auth/api"
import { auth } from "@/lib/auth"
import { db } from "@/db/connection"
import {
  deriveClientPlatform,
  touchUserClientPlatform,
} from "@/lib/client-platforms"
import { authDbFailureCount } from "@/lib/auth/db-failure-signal"
import {
  apiKeySessionMetadata,
  isApiKeySession,
  isApiKeyToken,
  presentedApiKey,
  type ApiKeyKind,
  type ApiKeyScope,
} from "@/lib/auth/api-key-kind"
import type { SpaceGrant } from "@/lib/spaces/context"
import { loadSpaceGrant } from "@/lib/spaces/grant"
import { TtlPromiseCache } from "@/lib/ttl-promise-cache"

type Session = Awaited<ReturnType<typeof auth.api.getSession>>

// FEED-76: what a credential resolved to — the session AND, when the request
// rode a SCOPED `expu_` key, the team/board scope that key was minted with.
export interface ResolvedCredential {
  session: Session
  /** Non-null only behind a scoped personal key (lib/auth/api-key-kind.ts). */
  keyScope: ApiKeyScope | null
  /** #EXP-1383: the kind of the `expu_` key behind the request (null = a
   *  cookie/bearer session): a team agent's scoped key reads `agent`. */
  keyKind?: ApiKeyKind | null
  /** #EXP-2028: the session a launcher key is bound to (null = unbound):
   *  an MCP-only credential that always speaks for that session. */
  keySessionId?: string | null
  /** #EXP-2161: the member space the key belongs to (`keyKind` `space` = the
   *  space's own key, `agent` = one minted through it; null = none). */
  keySpaceId?: string | null
}

// REV2-7: short-TTL cache for TOKEN-credentialed sessions only. The cookie
// strip below (bearerOnlyHeaders) deliberately bypasses Better Auth's 5-min
// cookieCache for bearer/`expu_` clients, so before this cache every one of a
// native client's 14 Electric shape long-poll renewals per ~60s cycle was a
// real session/apikey DB lookup (plus the customSession plugin's onboarding/
// dismissal resolver queries and the apiKey plugin's lastRequest write).
// Cookie-only (web) requests are NEVER cached here — cookieCache covers them.
//
// - Keys are sha256 hashes of the credential headers, so no raw bearer
//   secrets are retained in long-lived memory. The cookie cannot influence
//   the result (it is stripped on every miss), so token-only keying is sound.
// - `retain` drops null resolutions, so a dead/revoked token is never cached
//   and the shape-route 401 path semantics stay unchanged. A getSession
//   FAILURE is a rejected promise (SessionResolveError, below) — TtlPromiseCache
//   evicts rejected entries on settle, so a transient DB blip is never cached
//   either; both cost exactly one lookup per call.
// - The cached credential (Session + key scope) is SHARED across callers —
//   treat it as read-only (all current callers do). FEED-76: the scoped-key
//   lookup (one PK probe on `apikeys`, only for `expu_` credentials) rides
//   the same entry, so a key costs one getSession + one probe per TTL.
// - Revocation bound: revokePersonalApiKey / account deletion clear the cache
//   in-process; anything else (e.g. a mobile bearer sign-out's server-side
//   session row death) rides the 30s TTL — well inside the 5-min cookieCache
//   precedent web sessions already live with.
const SESSION_CACHE_TTL_MS = 30_000
const sessionCache = new TtlPromiseCache<ResolvedCredential>({
  ttlMs: SESSION_CACHE_TTL_MS,
  maxEntries: 2_000,
  retain: (resolved) => Boolean(resolved.session?.user),
})

export function invalidateSessionCache(): void {
  sessionCache.clear()
  cookieSessionIsKey.clear()
}

// #EXP-2864: a cookie session is a sign-in. One PK probe per session and TTL;
// only "a sign-in" is kept.
const cookieSessionIsKey = new TtlPromiseCache<boolean>({
  ttlMs: SESSION_CACHE_TTL_MS,
  maxEntries: 2_000,
  retain: (isKey) => !isKey,
})

async function cookieBelongsToApiKey(session: NonNullable<Session>): Promise<boolean> {
  if (isApiKeyToken(session.session?.token)) return true
  const id = session.session?.id
  if (!id) return false
  try {
    return await cookieSessionIsKey.get(`${session.user.id}\0${id}`, () => isApiKeySession(db, session))
  } catch (err) {
    throw new SessionResolveError(`Session lookup failed (api key probe)`, { cause: err })
  }
}

// The auth chokepoint for the general API surface (tRPC, shape proxies,
// attachment/image routes). Resolves a request to a session, accepting:
//   - the session cookie (web) and `Authorization: Bearer <sessionToken>` (mobile)
//     via the bearer plugin, and
//   - `Authorization: Bearer expu_...` UNSCOPED personal api keys (apiKey plugin).
// Human MCP clients' OAuth2 access tokens are deliberately NOT accepted here:
// those tokens are consent-scoped to selected teams/boards, and only
// the MCP tool layer enforces that scope — so /api/mcp is the only endpoint
// that resolves them (see lib/emcp/scope.ts). FEED-76: a SCOPED personal key
// is the same kind of credential and reads as unauthenticated here too; only
// /api/mcp resolves it (resolveMcpCredential) and confines it to its scope.
export async function resolveSession(request: Request): Promise<Session> {
  const resolved = await resolveCredentialCore(request)
  // #EXP-2028: a session-bound launcher key is MCP-only too.
  // #EXP-2161: a member space's keys reach only what asks for them by name
  // (`resolveSessionOrSpace`, the tRPC context, /api/mcp).
  if (resolved.keyScope || resolved.keySessionId || resolved.keySpaceId) return null
  touchClientPlatform(request, resolved.session)
  return resolved.session
}

/** #EXP-2161: `resolveSession` for the few routes a member space's OWN key
 *  may reach (the shape proxies, attachment reads): the session and the
 *  space it speaks through, read NOW (a space that ended = no session). An
 *  agent key minted through a space is MCP-only, like a session-bound one. */
export async function resolveSessionOrSpace(request: Request): Promise<{ session: Session; space: SpaceGrant | null }> {
  const resolved = await resolveCredentialCore(request)
  if (!resolved.keySpaceId) {
    if (resolved.keyScope || resolved.keySessionId) return { session: null, space: null }
    touchClientPlatform(request, resolved.session)
    return { session: resolved.session, space: null }
  }
  const userId = resolved.session?.user?.id
  if (!userId || resolved.keyScope || resolved.keyKind !== `space`) return { session: null, space: null }
  const space = await loadSpaceGrant(db, userId, resolved.keySpaceId)
  return space ? { session: resolved.session, space } : { session: null, space: null }
}

// /api/mcp's chokepoint: the session PLUS the key scope it must be confined
// to (`keyScope` null = the user's full membership).
export async function resolveMcpCredential(
  request: Request
): Promise<ResolvedCredential> {
  const resolved = await resolveCredentialCore(request)
  touchClientPlatform(request, resolved.session)
  return resolved
}

// EXP-759: the ONE place every authenticated API request passes (tRPC, all
// shape proxies, attachments, MCP) — record which client made it. Runs on
// cache hits too (the request is always in hand); throttled + fire-and-forget
// inside, never awaited, never throws.
function touchClientPlatform(request: Request, session: Session): void {
  const userId = session?.user?.id
  if (!userId) return
  const client = deriveClientPlatform(request)
  if (client) touchUserClientPlatform(db, { userId, ...client })
}

async function resolveCredentialCore(
  request: Request
): Promise<ResolvedCredential> {
  const authorization = request.headers.get(`authorization`)
  const apiKey = request.headers.get(`x-api-key`)
  if (!authorization && !apiKey) {
    // Cookie-only: the web app, a sign-in (an API key authenticates by
    // header). No session caching — cookieCache covers it.
    const session = await getSessionBearerOnly(request)
    const signIn = session?.user && !(await cookieBelongsToApiKey(session)) ? session : null
    return { session: signIn, keyScope: null, keyKind: null }
  }
  const cacheKey = createHash(`sha256`)
    .update(`${authorization ?? ``}\0${apiKey ?? ``}`)
    .digest(`base64url`)
  return sessionCache.get(cacheKey, async () => {
    const session = await getSessionBearerOnly(request)
    if (!session?.user || !presentedApiKey(request.headers)) {
      return { session, keyScope: null, keyKind: null }
    }
    let metadata
    try {
      metadata = await apiKeySessionMetadata(db, session)
    } catch (err) {
      throw new SessionResolveError(`Session lookup failed (api key scope)`, {
        cause: err,
      })
    }
    return {
      session,
      keyScope: metadata?.scope ?? null,
      keyKind: metadata?.kind ?? null,
      keySessionId: metadata?.sessionId ?? null,
      keySpaceId: metadata?.spaceId ?? null,
    }
  })
}

// Thrown when the session lookup itself FAILED (DB down, auth backend blip) —
// as opposed to resolving cleanly to "no session", which stays a null return.
// Callers must keep the two apart: swallowing a failure as null makes a
// transient outage look like a bad credential, and a native client answered
// 401 stops retrying and enters its unauthorized backoff (EXP-264).
export class SessionResolveError extends Error {}

// EXP-1313: the apiKey plugin REJECTS a credential by throwing (an
// `APIError` 401/403/404: `INVALID_API_KEY`, `KEY_NOT_FOUND`, a disabled or
// expired key) rather than resolving to null the way a dead session token
// does. That is a bad credential, not a lookup failure: it answers like any
// other unauthenticated request (401, no existence oracle) instead of a
// logged 500 with the plugin's stack. Anything else thrown (a 5xx APIError,
// a DB error) stays a SessionResolveError.
function isRejectedCredential(err: unknown): boolean {
  return (
    err instanceof APIError &&
    (err.statusCode === 401 || err.statusCode === 403 || err.statusCode === 404)
  )
}

async function getSessionBearerOnly(request: Request): Promise<Session> {
  let session: Session
  const failuresBefore = authDbFailureCount()
  try {
    session = await auth.api.getSession({ headers: bearerOnlyHeaders(request) })
  } catch (err) {
    if (isRejectedCredential(err)) return null
    throw new SessionResolveError(`Session lookup failed`, { cause: err })
  }
  if (session?.user) return session
  // REV2-20: null is ambiguous here — Better Auth's customSession plugin
  // catches a FAILED core lookup and answers null, so "logged out" and "the
  // session store is down" arrive identically. An auth database failure
  // recorded while this lookup was in flight breaks the tie (see
  // db-failure-signal.ts): report it as a failure so callers answer 503
  // instead of 401 / the anonymous sentinel shape.
  if (authDbFailureCount() !== failuresBefore) {
    throw new SessionResolveError(`Session lookup failed (auth database error)`)
  }
  return null
}

// A token-authenticated request (mobile session bearer or `expu_` api key in
// the `Authorization` / `x-api-key` header) MUST resolve its identity from the
// token alone. Better Auth sets a signed `__Secure-better-auth.session_data`
// cookie on every authenticated response (a 5-minute session-cache snapshot),
// and getSession trusts that cookie OVER the bearer. A client that shares one
// cookie jar across accounts on the same host (iOS ShapeClient did) therefore
// replays a PREVIOUS user's session_data cookie alongside the new user's bearer
// — and getSession resolves the request as the previous user, so shapes sync
// the old account's data under the new token (a cross-account leak that
// survives any client-side rebind). Strip the Cookie header when a token
// credential is present so the stale cache can't be hit; the bearer/apiKey
// plugins re-derive the session from their own header. Cookie-only (web)
// requests — which carry neither header — are untouched. (Matches
// shape-route.ts's `hasTokenCredentials`: both header forms are token creds.)
function bearerOnlyHeaders(request: Request): Headers {
  const hasToken =
    request.headers.get(`authorization`) || request.headers.get(`x-api-key`)
  if (!hasToken) return request.headers
  const headers = new Headers(request.headers)
  headers.delete(`cookie`)
  return headers
}

export async function resolveSessionUserId(
  request: Request
): Promise<string | null> {
  const session = await resolveSession(request)
  return session?.user?.id ?? null
}
