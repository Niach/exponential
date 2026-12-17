import { createFileRoute } from "@tanstack/react-router"
import { auth } from "@/lib/auth"
import { presentedApiKey } from "@/lib/auth/api-key-kind"
import { withProxyAttestedClientIp } from "@/lib/auth/client-ip"
import { guardMcpAuthorize } from "@/lib/auth/mcp-authorize-guard"
import { withCurrentAuthPath } from "@/lib/auth/legacy-auth-paths"
import { legacyProtectedResourceResponse } from "@/lib/auth/mcp-oauth-config"

// The Creem plugin registers session-facing endpoints we never call (nothing
// is sold since #EXP-2251; the plugin stays for the paid-era
// subscriptions' webhooks and future paid add-ons such as storage). Several of them are also unsafe to leave reachable: they act on
// an arbitrary body-supplied Creem id for any signed-in user
// (`create-portal` mints another customer's portal link,
// `cancel-subscription` cancels any subscription id). Only the webhook —
// the one plugin route we actually use — passes through.
function isBlockedCreemEndpoint(pathname: string): boolean {
  return (
    pathname.startsWith(`/api/auth/creem/`) &&
    pathname !== `/api/auth/creem/webhook`
  )
}

// The 1.6 paths (MCP OAuth under /mcp/*, OIDC callbacks under
// /oauth2/callback/*) are re-addressed to their 1.7 homes first
// (lib/auth/legacy-auth-paths.ts). MCP OAuth authorize requests then get a
// pre-flight (stale-client error page, forced prompt=consent) before
// better-auth handles them. EXP-503: both
// handlers hand better-auth a request whose x-forwarded-for is collapsed to
// the proxy-attested last hop, so its per-IP rate-limit buckets key on an
// address the client cannot rotate or spoof.
// #EXP-2161: the api-key plugin mocks a session for every Better Auth
// endpoint; a member space's keys (its own and the agent keys minted through
// it) reach none of them.
async function refuseSpaceKey(request: Request): Promise<Response | null> {
  if (!presentedApiKey(request.headers)) return null
  const { resolveMcpCredential } = await import(`@/lib/auth/resolve-bearer`)
  const resolved = await resolveMcpCredential(request).catch(() => undefined)
  if (resolved === undefined) return new Response(`Service Unavailable`, { status: 503, headers: { "retry-after": `5` } })
  return resolved.keyKind === `space` || resolved.keySpaceId ? new Response(`Forbidden`, { status: 403 }) : null
}

// Answers to an API key carry no cookie.
async function withoutSessionForKeys(request: Request, answer: Promise<Response>): Promise<Response> {
  const response = await answer
  if (!presentedApiKey(request.headers)) return response
  const headers = new Headers(response.headers)
  headers.delete(`set-cookie`)
  headers.delete(`set-auth-token`)
  return new Response(response.body, { status: response.status, statusText: response.statusText, headers })
}

async function handleGet(incoming: Request) {
  const refused = await refuseSpaceKey(incoming)
  if (refused) return refused
  const request = withCurrentAuthPath(incoming)
  const pathname = new URL(request.url).pathname
  if (isBlockedCreemEndpoint(pathname)) {
    return new Response(`Not found`, { status: 404 })
  }
  const legacyMetadata = legacyProtectedResourceResponse(pathname)
  if (legacyMetadata) return legacyMetadata
  if (pathname === `/api/auth/oauth2/authorize`) {
    const guarded = await guardMcpAuthorize(withProxyAttestedClientIp(request))
    if (`response` in guarded) return guarded.response
    return auth.handler(guarded.request)
  }
  return auth.handler(withProxyAttestedClientIp(request))
}

async function handlePost(incoming: Request) {
  const refused = await refuseSpaceKey(incoming)
  if (refused) return refused
  const request = withCurrentAuthPath(incoming)
  if (isBlockedCreemEndpoint(new URL(request.url).pathname)) {
    return new Response(`Not found`, { status: 404 })
  }
  return auth.handler(withProxyAttestedClientIp(request))
}

export const Route = createFileRoute(`/api/auth/$`)({
  server: {
    handlers: {
      GET: ({ request }) => withoutSessionForKeys(request, handleGet(request)),
      POST: ({ request }) => withoutSessionForKeys(request, handlePost(request)),
    },
  },
})
