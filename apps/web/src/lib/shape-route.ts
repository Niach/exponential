import { resolveSessionOrSpace, SessionResolveError } from "@/lib/auth/resolve-bearer"
import { checkClientVersion } from "@/lib/client-version"
import {
  isLiveRequest,
  prepareElectricUrl,
  prepareSubsetParams,
  proxyElectricRequest,
} from "@/lib/electric-proxy"
import { recordShapeRequest } from "@/lib/metrics/registry"
import { runInSpace, SPACE_KEY_MESSAGE } from "@/lib/spaces/context"
import { spaceMayReadShape, spaceShapeWhere } from "@/lib/spaces/shapes"

// True when the request carries explicit token credentials — an
// `Authorization` header (session bearer, `expu_` api key, or MCP OAuth
// token) or an `x-api-key` header. Session COOKIES are deliberately not
// counted: the web collection layer has no 401 recovery, so an expired
// cookie keeps the anonymous fallback and the router auth guard
// re-authenticates on next navigation.
function hasTokenCredentials(request: Request): boolean {
  return Boolean(
    request.headers.get(`authorization`) || request.headers.get(`x-api-key`)
  )
}

interface ShapeRouteHandlerOptions {
  // userId is null when the request is anonymous. Every shape is member-only
  // (EXP-180): the proxy is expected to return the impossible-match sentinel
  // in that case — anonymous callers sync nothing.
  getWhere?: (userId: string | null) => Promise<string | null | undefined>
  table: string
  // If true, anonymous requests are rejected with 401 even when getWhere can
  // produce a where clause. Use for tables that only make sense for an
  // authenticated user (notifications, push subscriptions, etc).
  requireAuth?: boolean
  // Optional column allowlist forwarded as Electric's `columns` param. Use to
  // keep sensitive columns out of a synced shape entirely (must include the
  // primary key). Set server-side, so clients cannot widen it. May be a
  // function of the resolved userId so anonymous requests can pin a TIGHTER
  // list than members (deterministic per caller class — columns are part of
  // Electric's shape identity, same stability rule as the where clause).
  columns?: string[] | ((userId: string | null) => string[] | undefined)
  // #EXP-1380: the shape loads on demand (TanStack DB `syncMode:
  // 'on-demand'`): its `subset__*` snapshot params are forwarded when they
  // only name its allowlisted `columns` (`prepareSubsetParams`).
  subsets?: boolean
  // #ERR-52: rewrites a 200 response's (buffered) body before it goes out:
  // ci-jobs caps its JSON columns so no synced row outgrows a client.
  transformBody?: (body: ArrayBuffer) => ArrayBuffer
}

export function createShapeRouteHandler({
  getWhere,
  table,
  requireAuth = false,
  columns,
  subsets = false,
  transformBody,
}: ShapeRouteHandlerOptions) {
  return async ({ request }: { request: Request }) => {
    // Outdated native clients get 426 before anything else — sync engines
    // treat it as a hard stop and the app shows its blocking update screen.
    const upgradeRequired = checkClientVersion(request)
    if (upgradeRequired) return upgradeRequired

    // Auth accepts the session cookie (web), `Authorization: Bearer
    // <sessionToken>` (iOS, Android), and personal `expu_` api keys via the
    // resolveSession chokepoint. Human MCP clients' OAuth2 access tokens are
    // deliberately NOT accepted — those are consent-scoped and only /api/mcp
    // resolves them (see lib/auth/resolve-bearer.ts) — so a presented MCP
    // token fails to resolve and 401s below. Null when anonymous.
    let session: Awaited<ReturnType<typeof resolveSessionOrSpace>>[`session`]
    let space: Awaited<ReturnType<typeof resolveSessionOrSpace>>[`space`]
    try {
      ;({ session, space } = await resolveSessionOrSpace(request))
    } catch (err) {
      if (!(err instanceof SessionResolveError)) throw err
      // The session LOOKUP failed (DB blip, auth backend down) — that is not a
      // bad credential and must never masquerade as one: a 401 makes native
      // sync engines drop into unauthorized backoff (or sign the user out)
      // over a transient outage. 503 + retry-after keeps them retrying.
      console.error(`[shape] session resolution failed:`, err)
      return new Response(`Service Unavailable`, {
        status: 503,
        headers: { "retry-after": `5`, "cache-control": `no-store` },
      })
    }

    // A request that PRESENTED token credentials but failed to resolve a
    // session (revoked api key, expired mobile session token, dead MCP token)
    // must NOT fall back to the anonymous where clause: that silently swaps
    // the shape identity with HTTP 200 and 409-loops native sync engines.
    // Explicit 401 so the client re-authenticates. Requests with no token
    // credentials at all keep the anonymous fallback — the impossible-match
    // sentinel, an empty shape rather than an error.
    if (!session && (requireAuth || hasTokenCredentials(request))) {
      return new Response(`Unauthorized`, { status: 401 })
    }

    // #EXP-2161: a member space's key reads the shapes of its contract only.
    if (space && !spaceMayReadShape(table)) {
      return new Response(SPACE_KEY_MESSAGE, { status: 403, headers: { "cache-control": `no-store` } })
    }

    const originUrl = prepareElectricUrl(request.url)
    originUrl.searchParams.set(`table`, table)

    const userId = session?.user?.id ?? null
    const resolvedColumns =
      typeof columns === `function` ? columns(userId) : columns
    if (resolvedColumns) {
      originUrl.searchParams.set(`columns`, resolvedColumns.join(`,`))
    }
    if (subsets && resolvedColumns) {
      const subset = prepareSubsetParams(request.url, resolvedColumns)
      if (!subset) {
        return new Response(`Bad Request`, { status: 400, headers: { "cache-control": `no-store` } })
      }
      for (const [key, value] of Object.entries(subset)) originUrl.searchParams.set(key, value)
    }

    // #EXP-2161: the one place a space's shapes narrow: its team set (inside
    // `runInSpace`) and its own sessions.
    const where = space
      ? await runInSpace(space, async () => spaceShapeWhere(space, table, await getWhere?.(userId)))
      : await getWhere?.(userId)

    if (where) {
      originUrl.searchParams.set(`where`, where)
    }

    // #EXP-2744: a shape's log keeps every change since the shape was made,
    // and a cold client replays all of it (a busy team: hundreds of
    // thousands of updates to sessions and pull requests). Compaction folds
    // the older updates of one row into one (Electric 1.8, every ~10 min).
    // Not part of the shape's identity: an existing shape keeps the setting it
    // was made with. An on-demand reader (`log=changes_only`) reads subsets,
    // never the log; the same endpoint's full readers (the natives) do.
    if (originUrl.searchParams.get(`log`) !== `changes_only`) originUrl.searchParams.set(`experimental_compaction`, `true`)

    // Pass the caller's Accept-Encoding along: the proxy gzips the (already
    // buffered) body for clients that advertise it, which is a ~10x cut on the
    // snapshot bodies mobile clients pay for on a cold cache.
    const start = performance.now()
    const response = await proxyElectricRequest(
      originUrl,
      request.signal,
      request.headers.get(`accept-encoding`),
      transformBody
    )
    recordShapeRequest(
      table,
      isLiveRequest(originUrl) ? `live` : `snapshot`,
      response.status,
      performance.now() - start
    )
    return response
  }
}
