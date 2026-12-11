// Test helper: a fake MCP server + OAuth authorization server behind one
// `fetch` stand-in. The MCP endpoint is https://mcp.example.com/mcp; its PRM
// answers ONLY at the path-suffixed well-known (the Sentry shape), naming
// https://auth.example.com as the AS. The token endpoint mints `at-<n>` /
// `rt-<n>` pairs and records every form it received; the MCP endpoint wants
// `Authorization: Bearer <a live access token>`, answers initialize as JSON
// with an `mcp-session-id` and tools/list as SSE.
export const MCP_URL = `https://mcp.example.com/mcp`
export const AS_ISSUER = `https://auth.example.com`

export interface FakeProviderOptions {
  cimd?: boolean
  registration?: boolean
  /** The refresh grant answers 400 invalid_grant. */
  refreshFails?: boolean
  /** The refresh answer carries no new refresh token. */
  refreshRotates?: boolean
  expiresIn?: number
  tools?: number
  /** Fields merged over the AS metadata document (hostile-provider cases). */
  metadata?: Record<string, unknown>
}

export interface FakeProvider {
  fetch: (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>
  calls: Array<{ method: string; url: string }>
  tokenForms: URLSearchParams[]
  /** #VAPP-184: every RFC 7009 revocation form. */
  revocationForms: URLSearchParams[]
  registrations: unknown[]
  mcpRequests: Array<{ headers: Headers; body: Record<string, unknown> }>
  liveTokens: Set<string>
}

const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": `application/json`, ...headers },
  })

export function fakeProvider(options: FakeProviderOptions = {}): FakeProvider {
  let minted = 0
  const provider: FakeProvider = {
    calls: [],
    tokenForms: [],
    revocationForms: [],
    registrations: [],
    mcpRequests: [],
    liveTokens: new Set(),
    fetch: async (input, init = {}) => {
      const url = typeof input === `string` ? input : input.toString()
      const method = (init.method ?? `GET`).toUpperCase()
      provider.calls.push({ method, url })
      if (url === `https://mcp.example.com/.well-known/oauth-protected-resource/mcp`) {
        return json({
          resource: MCP_URL,
          authorization_servers: [AS_ISSUER],
          scopes_supported: [`read`, `write`],
        })
      }
      if (url === `${AS_ISSUER}/.well-known/oauth-authorization-server`) {
        return json({
          issuer: AS_ISSUER,
          authorization_endpoint: `${AS_ISSUER}/authorize`,
          token_endpoint: `${AS_ISSUER}/token`,
          revocation_endpoint: `${AS_ISSUER}/revoke`,
          ...(options.registration === false
            ? {}
            : { registration_endpoint: `${AS_ISSUER}/register` }),
          client_id_metadata_document_supported: options.cimd === true,
          ...options.metadata,
        })
      }
      if (url.startsWith(`${AS_ISSUER}/register`) && method === `POST`) {
        provider.registrations.push(JSON.parse(String(init.body)))
        return json({ client_id: `dcr-client-${provider.registrations.length}` }, 201)
      }
      if (url === `${AS_ISSUER}/revoke` && method === `POST`) {
        const form = new URLSearchParams(String(init.body))
        provider.revocationForms.push(form)
        provider.liveTokens.delete(form.get(`token`) ?? ``)
        return new Response(null, { status: 200 })
      }
      if (url === `${AS_ISSUER}/token` && method === `POST`) {
        const form = new URLSearchParams(String(init.body))
        provider.tokenForms.push(form)
        if (form.get(`grant_type`) === `refresh_token` && options.refreshFails) {
          return json({ error: `invalid_grant`, error_description: `refresh token revoked` }, 400)
        }
        minted += 1
        const access = `at-${minted}`
        provider.liveTokens.add(access)
        const rotate =
          form.get(`grant_type`) === `authorization_code` || options.refreshRotates !== false
        return json({
          access_token: access,
          token_type: `bearer`,
          expires_in: options.expiresIn ?? 3600,
          ...(rotate ? { refresh_token: `rt-${minted}` } : {}),
        })
      }
      if (url === MCP_URL) {
        const headers = new Headers(init.headers)
        if (method === `DELETE`) return new Response(null, { status: 204 })
        const body = JSON.parse(String(init.body)) as Record<string, unknown>
        provider.mcpRequests.push({ headers, body })
        const auth = headers.get(`authorization`) ?? ``
        if (!provider.liveTokens.has(auth.replace(/^Bearer /, ``))) {
          return json({ error: `unauthorized` }, 401, {
            "www-authenticate": `Bearer resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource/mcp"`,
          })
        }
        if (body.method === `initialize`) {
          return json(
            { jsonrpc: `2.0`, id: body.id, result: { protocolVersion: `2025-06-18`, capabilities: { tools: {} }, serverInfo: { name: `fake`, version: `1.0.0` } } },
            200,
            { "mcp-session-id": `sess-1` }
          )
        }
        if (body.method === `notifications/initialized`) {
          return new Response(null, { status: 202 })
        }
        if (body.method === `tools/list`) {
          const tools = Array.from({ length: options.tools ?? 3 }, (_, i) => ({ name: `t${i}`, inputSchema: { type: `object` } }))
          const sse =
            `: keep-alive\n\n` +
            `event: message\ndata: ${JSON.stringify({ jsonrpc: `2.0`, method: `notifications/progress` })}\n\n` +
            `event: message\ndata: ${JSON.stringify({ jsonrpc: `2.0`, id: body.id, result: { tools } })}\n\n`
          return new Response(sse, { status: 200, headers: { "content-type": `text/event-stream` } })
        }
      }
      return new Response(`not found`, { status: 404 })
    },
  }
  return provider
}

// #EXP-2680: a fake MCP 2026-07-28 server (no sessions, `server/discover`)
// that advertises the Events extension (SEP-3415) with one event,
// `issue.created`, offered by `delivery`. `events/poll` answers the queued
// occurrences after the cursor; `events/subscribe` first runs `verify`
// (the webhook verification the server does inside the call).
export const EVENTS_URL = `https://events.example.com/mcp`

export interface FakeEventsServer {
  fetch: (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>
  requests: Array<{ headers: Headers; body: Record<string, unknown> }>
  occurrences: Array<{ eventId: string; name: string; timestamp: string; data: unknown }>
  subscribed: Array<Record<string, unknown>>
  unsubscribed: Array<Record<string, unknown>>
  verify: ((params: Record<string, unknown>) => Promise<void>) | null
}

export function fakeEventsServer(options: { delivery?: string[]; events?: boolean } = {}): FakeEventsServer {
  const server: FakeEventsServer = {
    requests: [],
    occurrences: [],
    subscribed: [],
    unsubscribed: [],
    verify: null,
    fetch: async (input, init = {}) => {
      const url = typeof input === `string` ? input : input.toString()
      if (url !== EVENTS_URL || (init.method ?? `GET`).toUpperCase() !== `POST`) return new Response(null, { status: 405 })
      const headers = new Headers(init.headers)
      const body = JSON.parse(String(init.body)) as Record<string, unknown>
      server.requests.push({ headers, body })
      if (body.id === undefined) return new Response(null, { status: 202 })
      const params = (body.params ?? {}) as Record<string, unknown>
      const reply = (result: Record<string, unknown>) => json({ jsonrpc: `2.0`, id: body.id, result: { resultType: `complete`, ...result } })
      switch (body.method) {
        case `server/discover`:
          return reply({
            supportedVersions: [`2026-07-28`],
            capabilities: { tools: {}, ...(options.events === false ? {} : { extensions: { "io.modelcontextprotocol/events": {} } }) },
            _meta: { "io.modelcontextprotocol/serverInfo": { name: `fake-events`, version: `1.0.0` } },
            ttlMs: 0,
            cacheScope: `private`,
          })
        case `tools/list`:
          return reply({ tools: [{ name: `t0`, inputSchema: { type: `object` } }], ttlMs: 0, cacheScope: `private` })
        case `events/list`:
          return reply({
            events: [
              {
                name: `issue.created`,
                description: `An issue was created`,
                delivery: options.delivery ?? [`poll`, `webhook`],
                inputSchema: { type: `object` },
                payloadSchema: { type: `object` },
              },
            ],
          })
        case `events/poll`: {
          const after = params.cursor === null ? server.occurrences.length : Number(String(params.cursor).replace(`c-`, ``))
          const events = server.occurrences.slice(after).map((event, i) => ({ ...event, cursor: `c-${after + i + 1}` }))
          return reply({ events, cursor: `c-${server.occurrences.length}`, truncated: false, hasMore: false, nextPollMs: 30000 })
        }
        case `events/subscribe`:
          server.subscribed.push(params)
          if (server.verify) await server.verify(params)
          return reply({ id: `sub_1`, refreshBefore: `2099-01-01T00:00:00.000Z`, cursor: `c-${server.occurrences.length}`, truncated: false })
        case `events/unsubscribe`:
          server.unsubscribed.push(params)
          return reply({})
        default:
          return json({ jsonrpc: `2.0`, id: body.id, error: { code: -32601, message: `Method not found` } }, 404)
      }
    },
  }
  return server
}
