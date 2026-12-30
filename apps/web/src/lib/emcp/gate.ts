// #EXP-1491: eMCP's ONE inbound gate, token → member → grant → access →
// audit, shared by `/api/mcp` and the coming `/api/mcp/apps` (#VAPP-181).
// An endpoint is a TOOL PROVIDER: given the authenticated caller it builds
// the MCP server for this request (stateless transport, rebuilt per POST);
// Exponential's 24 tools are one (`exponentialToolProvider`). The gate owns
// everything around it: credentials, the 401 with the protected-resource
// hint, the acting session's confinement and sign of life, the transport,
// and the `mcp_calls` row of every request (audit.ts; #NEW-147: every method).
import { runInSpace, SPACE_KEY_MESSAGE, type SpaceGrant } from "@/lib/spaces/context"
import { assertSessionOnSpace } from "@/lib/spaces/gate"
import { loadSpaceGrant } from "@/lib/spaces/grant"
import {
  createMcpHandler,
  isLegacyRequest,
  WebStandardStreamableHTTPServerTransport,
  type McpServer,
  type Server,
} from "@modelcontextprotocol/server"
import { clientContextOf } from "@exp/emcp/protocol"
import { and, eq, or } from "drizzle-orm"
import { db } from "@/db/connection"
import { users } from "@/db/auth-schema"
import { sessions } from "@/db/schema"
import { learnKeySignIn } from "@/lib/auth/device-sign-ins"
import { getPersonalTeamId, getUserTeamIds } from "@/lib/auth/membership"
import { resolveMcpCredential, SessionResolveError } from "@/lib/auth/resolve-bearer"
import { jsonResponse } from "@/lib/emcp/helpers"
import { serveEventsStream } from "@/lib/emcp/events-mcp"
import { serveSubscriptionsListen, type ListenSource } from "@/lib/emcp/subscriptions-listen"
import { eventDescriptors } from "@/lib/events-feed"
import { readableTeamIds } from "@/lib/events-feed"
import { auditedRequests, auditRows, recordMcpCalls, trackMcpAudit, type AuditOptions } from "@/lib/emcp/audit"
import { deviceHistoryOn, resolveMcpToolGates, type McpToolGates } from "@/lib/emcp/gates"
import { MCP_SESSION_HEADER, parseMcpSessionHeader } from "@/lib/emcp/session-header"
import { actingSession } from "@exp/emcp/access"
import { createExponentialMcpServer, type McpUser } from "@/lib/emcp/server"
import { hasEndedSince } from "@/lib/auth/access-ends"
import { grantOf, NO_CLIENT, principalOf, type ClientContext } from "@/lib/emcp/request-context"
import { callOf, type McpCall } from "@/lib/emcp/mrtr"
import {
  FULL_ACCESS,
  resolveMcpAccessForGrant,
  resolveMcpTokenAccess,
  withinMemberTeams,
  type McpAccess,
} from "@/lib/emcp/scope"
import {
  actingSessionForRequest,
  confineMcpAccessToActingSession,
  movedAssistantKeyScope,
  shareActingSessions,
} from "@/lib/sessions/acting"
import type { ApiKeyKind, ApiKeyScope } from "@/lib/auth/api-key-kind"
import { hostedByCondition } from "@/lib/sessions/host"
import { touchSessionActivity } from "@/lib/sessions/watchdog"
import { runAsSession } from "@/lib/apps/automation-scope"
import { requestWithViaAppClaim } from "@/lib/apps/via-app-claim"

/** Who a request acts as, after the gate. */
export interface EmcpCaller {
  user: McpUser
  access: McpAccess
  /** The OAuth client of a token; null for a cookie, a session bearer or an
   * `expu_` key. */
  clientId: string | null
  /** The token's sign-in (`mcp_sign_ins`); null without one. */
  signInId?: string | null
  /** The X-Exp-Session-Id row this request runs inside (unverified: tools
   * check ownership; `gates.inSession` says whether it is the caller's). */
  sessionId: string | null
  gates: McpToolGates
  /** #NEW-144: the credential an MRTR requestState is sealed to
   *  (`oauth:<signInId>`, `key:<keyId>` or `member`). */
  grant: string
  /** #NEW-144: what this request's client declared, read once off its
   *  body (2026-07-28: the per-request `_meta` envelope; set by `serveMcp`). */
  client?: ClientContext
  /** #NEW-144: the one call this request serves (what an MRTR state binds). */
  call?: McpCall
  /** When the request came, before its credential was read (unix ms). */
  since?: number
  /** The member's own session or key; null for an OAuth token. */
  credentialId?: string | null
}

/** #VAPP-181: what an endpoint adds to its audit rows: the team, the app of
 * each call and how its answers classify. */
export interface ServeOptions extends AuditOptions {
  teamId?: string | null
}

type Served = McpServer | Server | Response | { server: McpServer | Server; audit: ServeOptions }

/** Builds the MCP server one request talks to (#VAPP-181: async, with its
 * audit options, or the Response that refuses it, e.g. a token without an
 * apps grant). */
export type ToolProvider = ((caller: EmcpCaller, request: Request) => Served | Promise<Served>) & {
  /** #EXP-2679: the lists a 2026-07-28 `subscriptions/listen` on this
   *  endpoint may watch (subscriptions-listen.ts), or the Response that
   *  refuses the caller. Absent = it agrees to nothing. */
  listen?: (caller: EmcpCaller, request: Request) => Promise<ListenSource[] | Response>
}

export const exponentialToolProvider: ToolProvider = async (caller, request) =>
  createExponentialMcpServer(
    caller.user,
    // VAPP-231: an app host's checked claim makes its writes read "via <app>".
    await requestWithViaAppClaim(request, caller.user.id, caller.access),
    caller.access,
    caller.sessionId,
    caller.gates,
    {
      client: caller.client ?? NO_CLIENT,
      principal: principalOf(caller),
      ...(caller.call ? { call: caller.call } : {}),
    }
  )

// #EXP-2679: /api/mcp agrees to `eventsListChanged` (SEP-3415 §Listing
// Available Events: the names of the descriptors the caller may subscribe to,
// builtins + declared sources + the teams' own) for an external caller, like
// the events extension itself. Never `toolsListChanged`: the tool list is
// fixed per credential and request headers (gates.ts), so it cannot change
// under an open stream.
exponentialToolProvider.listen = async (caller) => {
  if (caller.sessionId) return []
  const teamIds = await readableTeamIds(caller.user.id, caller.access)
  return [{ key: `eventsListChanged`, fingerprint: async () => (await eventDescriptors(teamIds)).map((d) => d.name).join(`\n`) }]
}

// Session cookies, bearer session tokens, and UNSCOPED personal `expu_` api
// keys are the user's own credentials → full membership access. A SCOPED key
// (FEED-76) is confined to the teams/boards chosen at mint, exactly like an
// OAuth2 access token (human MCP clients like Claude) is confined to the
// consent grant it resolves through.
async function resolveCredential(
  request: Request
): Promise<{
  userId: string
  clientId: string | null
  signInId?: string | null
  access: McpAccess
  keySessionId?: string | null
  /** #EXP-2161: the member space the agent key was minted through. */
  space?: SpaceGrant
  /** A scoped `expu_` key's row id, kind and stored scope (#EXP-2079). */
  key?: { id: string | null; kind: ApiKeyKind | null; scope: ApiKeyScope }
  /** #EXP-1153: the RFC 8707 resources an OAuth token was minted for. */
  resources?: string[] | null
  /** The member's own credential: the session's or the key's id. */
  credentialId?: string | null
} | null> {
  const { session, keyScope, keyKind, keySessionId, keySpaceId } = await resolveMcpCredential(request)
  if (session?.user) {
    const userId = session.user.id
    const credentialId = session.session?.id ?? null
    // #EXP-2161: a space's own key is no MCP credential; an agent key minted
    // through it lives while the space does and reaches its teams only.
    if (keyKind === `space`) return null
    if (keySpaceId) {
      const space = await loadSpaceGrant(db, userId, keySpaceId)
      if (!space) return null
      const teamIds = keyScope && !keyScope.assistant ? space.reach.filter((id) => keyScope.teamIds.includes(id)) : space.reach
      return {
        userId,
        clientId: null,
        access: await resolveMcpAccessForGrant({ allTeams: false, teamIds, boardIds: [] }, keyScope ? `agent` : `session`),
        keySessionId: keySessionId ?? null,
        space,
        credentialId,
      }
    }
    // #EXP-2028: a session-bound launcher key carries the member's access,
    // always clamped below to its session's tree.
    if (!keyScope) return { userId, clientId: null, access: FULL_ACCESS, keySessionId: keySessionId ?? null, credentialId }
    // #EXP-1720: the Assistant's key reaches the member's teams of the moment
    // (the acting session's clamp narrows it to the turn's pick).
    const grant = keyScope.assistant
      ? { allTeams: false, teamIds: await getUserTeamIds(userId), boardIds: [] }
      : keyScope
    // #EXP-1383: a team agent's key (one team) words its denials as such.
    return {
      userId,
      clientId: null,
      access: await withinMemberTeams(await resolveMcpAccessForGrant(grant, keyKind === `agent` ? `agent` : `apiKey`), userId),
      key: { id: session.session?.id ?? null, kind: keyKind ?? null, scope: keyScope },
      credentialId,
    }
  }

  const authz = request.headers.get(`authorization`)
  const bearer = authz?.match(/^Bearer\s+(.+)$/i)?.[1]
  if (!bearer) return null

  const token = await resolveMcpTokenAccess(bearer)
  if (!token) return null
  return { userId: token.userId, clientId: token.clientId, signInId: token.signInId, access: token.access, resources: token.resources }
}

/** #EXP-1153: the ChatGPT/Codex plugin's endpoint (plugin/server.ts). */
export const PLUGIN_PATH = `/api/mcp/plugin`
export const PLUGIN_RESOURCE_METADATA_PATH = `/.well-known/oauth-protected-resource/api/mcp/plugin`
export const PLUGIN_ONLY_TOKEN_MESSAGE = `This sign-in was made for the Exponential plugin and works only at ${PLUGIN_PATH}.`

const pathOf = (request: Request) => new URL(request.url).pathname.replace(/\/+$/, ``)

/** A token minted for the plugin's resource alone: the plugin's curated
 *  tools are a server-side limit of that connection, so no other endpoint
 *  takes it (a token naming no resource, or another one too, is not one). */
export function pluginOnlyToken(resources: readonly string[] | null | undefined): boolean {
  const paths = (resources ?? []).map((resource) => {
    try {
      return new URL(resource).pathname.replace(/\/+$/, ``)
    } catch {
      return ``
    }
  })
  // The provider always admits its own userinfo endpoint as an audience; it
  // grants no MCP endpoint, so it never makes a plugin token a full one.
  const mcp = paths.filter((path) => !path.endsWith(`/oauth2/userinfo`))
  return mcp.length > 0 && mcp.every((path) => path === PLUGIN_PATH)
}

/** #VAPP-182: the apps endpoint has protected-resource metadata of its own
 * (`resource` = `/api/mcp/apps`), so a client authorizes for it and the
 * consent page asks for apps (lib/auth/mcp-authorize-guard.ts). */
export const APPS_RESOURCE_METADATA_PATH = `/.well-known/oauth-protected-resource/api/mcp/apps`

function unauthorized(request: Request): Response {
  const baseURL = process.env.BETTER_AUTH_URL?.replace(/\/$/, ``) ?? ``
  const path = pathOf(request)
  const metadata =
    path === `/api/mcp/apps`
      ? APPS_RESOURCE_METADATA_PATH
      : path === PLUGIN_PATH
        ? PLUGIN_RESOURCE_METADATA_PATH
        : `/api/auth/.well-known/oauth-protected-resource`
  const wwwAuthenticate = baseURL ? `Bearer resource_metadata="${baseURL}${metadata}"` : `Bearer`
  return new Response(
    JSON.stringify({
      jsonrpc: `2.0`,
      error: {
        code: -32000,
        message: `Unauthorized: Authentication required`,
        "www-authenticate": wwwAuthenticate,
      },
      id: null,
    }),
    {
      status: 401,
      headers: {
        "content-type": `application/json`,
        "WWW-Authenticate": wwwAuthenticate,
        "Access-Control-Expose-Headers": `WWW-Authenticate`,
      },
    }
  )
}

/** #EXP-2028: the refusal of a session-bound key's request that names
 *  another session, or whose session no longer resolves as the caller's. */
export const BOUND_KEY_MISMATCH_MESSAGE = `This key speaks for one session only: the request named another one.`
export const BOUND_KEY_UNKNOWN_MESSAGE = `This key's session has ended, no longer exists or is no longer yours.`

/** How long a session's key outlives its end: the agent's last calls. */
const ENDED_KEY_GRACE_MS = 2 * 60_000

async function endedAWhileAgo(sessionId: string): Promise<boolean> {
  const [row] = await db.select({ status: sessions.status, endedAt: sessions.endedAt }).from(sessions).where(eq(sessions.id, sessionId)).limit(1)
  return row?.status === `ended` && row.endedAt !== null && Date.now() - row.endedAt.getTime() > ENDED_KEY_GRACE_MS
}

/** The same request, carrying `X-Exp-Session-Id: sessionId` (what every
 *  tool and tRPC procedure behind the gate reads). */
async function withSessionHeader(request: Request, sessionId: string): Promise<Request> {
  const headers = new Headers(request.headers)
  headers.set(MCP_SESSION_HEADER, sessionId)
  const hasBody = request.method !== `GET` && request.method !== `HEAD`
  return new Request(request.url, {
    method: request.method,
    headers,
    body: hasBody ? await request.clone().arrayBuffer() : undefined,
    signal: request.signal,
  })
}

/** The caller, or the Response that refuses the request. `request` = the
 *  one to serve (#EXP-2028: a session-bound key's carries its session's
 *  header). */
export async function authenticateMcpRequest(
  incoming: Request
): Promise<{ caller: EmcpCaller; request: Request; space?: SpaceGrant } | { response: Response }> {
  let resolved: Awaited<ReturnType<typeof resolveCredential>>
  try {
    resolved = await resolveCredential(incoming)
  } catch (err) {
    if (!(err instanceof SessionResolveError)) throw err
    console.error(`[mcp] session resolution failed:`, err)
    return { response: new Response(`Service Unavailable`, { status: 503, headers: { "retry-after": `5`, "cache-control": `no-store` } }) }
  }
  if (!resolved) return { response: unauthorized(incoming) }
  if (pluginOnlyToken(resolved.resources) && pathOf(incoming) !== PLUGIN_PATH) {
    return { response: jsonResponse(403, { error: PLUGIN_ONLY_TOKEN_MESSAGE }) }
  }

  const [user] = await db.select().from(users).where(eq(users.id, resolved.userId)).limit(1)
  if (!user) return { response: jsonResponse(401, { error: `User not found for token` }) }

  // EXP-637: parsed once per request; ownership is enforced per tool.
  const headerSessionId = parseMcpSessionHeader(incoming)
  // #EXP-2028 (access.json `actingSession`): a key bound to a session
  // speaks for it with or without the header, so the agent of a plain chat
  // on the direct wiring cannot leave the header off and escape its tree's
  // clamp; a header naming another session, or a bound session that no
  // longer resolves as the caller's, is refused.
  const keySessionId = resolved.keySessionId ?? null
  // #EXP-2161: a space's agent key speaks for a session running on the space.
  const space = resolved.space
  if (space) {
    const named = keySessionId ?? headerSessionId
    const onSpace = named ? await assertSessionOnSpace(db, space, named).then(() => true, () => false) : false
    if (!onSpace) return { response: jsonResponse(403, { error: SPACE_KEY_MESSAGE }) }
  }
  let request = incoming
  if (keySessionId) {
    const bound = await actingSessionForRequest(incoming, user.id, keySessionId)
    const verdict = actingSession({ keySessionId, headerSessionId, resolves: bound !== null && !(await endedAWhileAgo(keySessionId)) })
    if (`refused` in verdict) {
      const message = verdict.refused === `mismatch` ? BOUND_KEY_MISMATCH_MESSAGE : BOUND_KEY_UNKNOWN_MESSAGE
      return { response: jsonResponse(403, { error: message }) }
    }
    if (headerSessionId === null) {
      request = await withSessionHeader(incoming, keySessionId)
      shareActingSessions(incoming, request)
    }
  }
  const sessionId = keySessionId ?? headerSessionId
  // #EXP-1383 (defense in depth behind the team agent's scoped key): a
  // request speaking for an AGENT-tree session of the caller's (its root has
  // `agent_id`) is confined to that session's team, whatever credential
  // carried it. A foreign session id changes nothing (the header grants
  // nothing on its own).
  const inSpace = <T>(run: () => T): T => (space ? runInSpace(space, run) : run())
  const access = await inSpace(() => accessForActingSession(resolved, request, user.id, sessionId))
  // EXP-1374: a tool call by a session of the caller's is its sign of life
  // (the stuck rule); best effort, never in the request's way.
  if (sessionId) {
    void touchSessionActivity(
      and(eq(sessions.id, sessionId), or(eq(sessions.userId, user.id), hostedByCondition(user.id)))!
    ).catch(() => {})
    // #EXP-2934: whose computer a key from before the links belongs to.
    if (resolved.key?.id && resolved.key.kind === `agent` && !space) {
      void learnKeySignIn(db, user.id, resolved.key.id, sessionId).catch(() => {})
    }
  }
  // EXP-660: which conditional tool families this caller gets to see.
  // #EXP-2341: + whether the device gateway reports a history index.
  const gates = { ...(await inSpace(() => resolveMcpToolGates(user.id, access, sessionId))), deviceHistory: deviceHistoryOn(request) }
  const grant = grantOf({ clientId: resolved.clientId, signInId: resolved.signInId, keyId: resolved.key?.id ?? null })
  return { caller: { user, access, clientId: resolved.clientId, signInId: resolved.signInId ?? null, sessionId, gates, grant, credentialId: resolved.credentialId ?? null }, request, ...(space ? { space } : {}) }
}

/** The access of a request speaking for `sessionId`: the credential's,
 *  confined to the session's tree. #EXP-2079: a moved Assistant conversation
 *  still live on the team key it launched with resolves as the Assistant's
 *  scope first (`movedAssistantKeyScope`). */
export async function accessForActingSession(
  resolved: {
    access: McpAccess
    clientId?: string | null
    space?: SpaceGrant
    key?: { id: string | null; kind: ApiKeyKind | null; scope: ApiKeyScope }
  },
  request: Request,
  userId: string,
  sessionId: string | null
): Promise<McpAccess> {
  const moved = resolved.key ? await movedAssistantKeyScope(resolved.key, request, userId, sessionId) : null
  const base = moved ? await resolveMcpAccessForGrant(moved, `agent`) : resolved.access
  // #FEED-347: the member's own credential (no OAuth client, no scoped key, no space key).
  const ownCredential = resolved.clientId === null && !resolved.key && !resolved.space
  const access = await confineMcpAccessToActingSession(base, request, userId, sessionId, ownCredential)
  // #FEED-382: the member's own credential, or the agent key their launcher
  // minted (the Assistant's, a team agent's), acts with the member's rights;
  // an OAuth grant, a scoped personal key or a space key does not.
  const memberRights = !resolved.clientId && !resolved.space && (!resolved.key || resolved.key.kind === `agent`)
  return memberRights && !access.full ? { ...access, memberRights: true } : access
}

/** The team an audit row names: the one team a confined access reaches,
 * else none (a full-access call may touch any of the member's teams). */
export function auditTeamId(access: McpAccess): string | null {
  if (access.full || access.visibleTeamIds.size !== 1) return null
  return [...access.visibleTeamIds][0]!
}

async function actingAuditTeam(request: Request, caller: EmcpCaller): Promise<string | null> {
  if (!caller.gates.inSession || !caller.sessionId) return null
  const acting = await actingSessionForRequest(request, caller.user.id, caller.sessionId)
  if (!acting?.rootAgentId || !caller.access.visibleTeamIds.has(acting.teamId)) return null
  return acting.teamId === (await getPersonalTeamId(caller.user.id)) ? null : acting.teamId
}

/** Gate a POST, serve it through `provider`, audit its tool calls. */
export async function serveMcp(
  incoming: Request,
  provider: ToolProvider,
  options: ServeOptions = {}
): Promise<Response> {
  const since = Date.now()
  const gated = await authenticateMcpRequest(incoming)
  if (`response` in gated) return gated.response
  gated.caller.since = since
  // #EXP-2161: every read and write of the call narrows to its space.
  return gated.space
    ? runInSpace(gated.space, () => serveGated(gated.caller, gated.request, provider, options))
    : serveGated(gated.caller, gated.request, provider, options)
}

// #EXP-2867: `createMcpHandler` warns "responseMode: 'json' drops mid-call
// notifications" on EVERY construction, and we build one per request (the
// server is per request): 595k of 603k GlitchTip log rows on 2026-12-16.
// JSON answers are our choice (handleMcpPost's doc), so that one warning is
// logged once per process and swallowed after. The swap is safe: the
// constructor is synchronous, nothing else runs in between.
const JSON_MODE_WARNING = `responseMode: 'json' drops mid-call`
let jsonModeWarned = false
export function createJsonMcpHandler(server: McpServer | Server): ReturnType<typeof createMcpHandler> {
  const warn = console.warn
  console.warn = (...args: unknown[]) => {
    if (typeof args[0] === `string` && args[0].startsWith(JSON_MODE_WARNING)) {
      if (jsonModeWarned) return
      jsonModeWarned = true
    }
    warn(...args)
  }
  try {
    return createMcpHandler(() => server, { legacy: `reject`, responseMode: `json` })
  } finally {
    console.warn = warn
  }
}

/**
 * #NEW-144: one POST through `server`, in the era it speaks. A 2026-07-28
 * request (the per-request `_meta` envelope) goes to the SDK's modern
 * handler: `server/discover`, the envelope checks, `resultType`, MRTR; a
 * 2025 one (`initialize`, and every later request of a 2025-06-18 or
 * 2025-11-25 client) to the stateless Streamable HTTP transport as before.
 * Both answer JSON, never a stream: a modern `subscriptions/listen` (a
 * long-lived stream) is served by `serveGated` before it gets here
 * (#EXP-2679); one that reaches this per-request server is refused. The 2025
 * GET stream of `/api/mcp/apps` stays.
 */
export async function handleMcpPost(server: McpServer | Server, request: Request, body?: unknown): Promise<Response> {
  if (await isLegacyRequest(request)) {
    const transport = new WebStandardStreamableHTTPServerTransport({
      sessionIdGenerator: undefined,
      enableJsonResponse: true,
    })
    try {
      await server.connect(transport)
      return await transport.handleRequest(request)
    } finally {
      await transport.close().catch(() => {})
    }
  }
  const message = body === undefined ? await request.clone().json().catch(() => null) : body
  if ((message as { method?: unknown } | null)?.method === `subscriptions/listen`) {
    const id = (message as { id?: unknown }).id ?? null
    return jsonResponse(200, { jsonrpc: `2.0`, id, error: { code: -32601, message: `subscriptions/listen is not served by this endpoint` } })
  }
  const modern = createJsonMcpHandler(server)
  try {
    return await modern.fetch(request)
  } finally {
    await modern.close().catch(() => {})
  }
}

const SLOW_BODY_MS = 1000

async function serveGated(gatedCaller: EmcpCaller, request: Request, provider: ToolProvider, options: ServeOptions): Promise<Response> {

  const body: unknown = await request
    .clone()
    .json()
    .catch(() => null)
  // A body that took its time: the credential was read before it came.
  const { since } = gatedCaller
  if (since !== undefined && Date.now() - since > SLOW_BODY_MS && (await hasEndedSince(db, gatedCaller.user.id, since))) return unauthorized(request)
  // #NEW-144: the client's declared capabilities, read ONCE (ctx.client).
  const call = callOf(body)
  const caller: EmcpCaller = { ...gatedCaller, client: clientContextOf(body), ...(call ? { call } : {}) }

  // #EXP-2678: SEP-3415 `events/stream` is a POST answered as a long-lived
  // SSE stream, which the per-request SDK server cannot hold: served beside
  // it (events-mcp.ts) for an external 2026-07-28 caller of /api/mcp.
  if ((body as { method?: unknown } | null)?.method === `events/stream`) {
    if (provider === exponentialToolProvider && !caller.sessionId && caller.client?.era === `modern`) {
      const message = body as { id?: unknown; params?: unknown }
      return serveEventsStream({ userId: caller.user.id, access: caller.access, since: caller.since, signInId: caller.signInId ?? null, credentialId: caller.credentialId ?? null }, message, { signal: request.signal })
    }
    return jsonResponse(200, { jsonrpc: `2.0`, id: (body as { id?: unknown } | null)?.id ?? null, error: { code: -32601, message: `Method not found` } })
  }

  // #EXP-2679: MCP 2026-07-28 `subscriptions/listen` is a POST answered as
  // a long-lived SSE stream (subscriptions-listen.ts) over the lists this
  // endpoint serves (`provider.listen`); a 2025 caller has no such method.
  if ((body as { method?: unknown } | null)?.method === `subscriptions/listen` && caller.client?.era === `modern`) {
    const sources = (await provider.listen?.(caller, request)) ?? []
    if (sources instanceof Response) return sources
    return serveSubscriptionsListen(body as { id?: unknown; params?: unknown }, sources, { signal: request.signal })
  }

  const served = await provider(caller, request)
  if (served instanceof Response) return served
  // `audit` tells the pair apart (an McpServer has a `server` of its own).
  const { server, audit } = `audit` in served ? served : { server: served, audit: options }
  // #NEW-147: every request is audited (`mcp_calls.method`), not only tools/call.
  const audited = auditedRequests(body, audit).length > 0
  const started = performance.now()
  // #EXP-1720: an Assistant tree's request reaches several teams; its rows
  // name the team its session works in (a child in its target team), never
  // the personal team (null there: a cross-team read).
  const actingTeam = audited ? await actingAuditTeam(request, caller) : null
  try {
    // #VAPP-236: what this call writes or emits names the caller's own
    // session (the agent loop guard of app automations).
    const response = await runAsSession(caller.gates.inSession ? caller.sessionId : null, () => handleMcpPost(server, request, body))
    if (audited) {
      const latencyMs = performance.now() - started
      trackMcpAudit(response
        .clone()
        .json()
        .catch(() => null)
        .then((answer) =>
          recordMcpCalls(
            auditRows(
              {
                userId: caller.user.id,
                clientId: caller.clientId,
                signInId: caller.signInId ?? null,
                teamId: audit.teamId !== undefined ? audit.teamId : (auditTeamId(caller.access) ?? actingTeam),
                appId: null,
                // #EXP-1798: the session only when it is the caller's own.
                sessionId: caller.gates.inSession ? caller.sessionId : null,
              },
              body,
              answer,
              latencyMs,
              audit
            )
          )
        ))
    }
    return response
  } finally {
    await server.close().catch(() => {})
  }
}
