// THE server's MCP client of team upstreams (#EXP-2680: MCP 2026-07-28), on
// the official @modelcontextprotocol/client: `connect` probes with
// `server/discover` (2026-07-28 §Discovery; every request then carries the
// per-request `_meta` envelope and the MCP-Protocol-Version / Mcp-Method
// headers, no session) and falls back to the 2025 `initialize` handshake for
// an older server (§Backward Compatibility with Initialization-Based
// Versions; its `Mcp-Session-Id` then rides every request). An
// `input_required` result (§Multi Round-Trip Requests) is retried by the SDK
// with the echoed `requestState`; we declare no elicitation, sampling or
// roots, so a server may ask for nothing else. Every request declares the
// Events extension (SEP-3415 §Capability Negotiation, @exp/emcp
// upstream.json `events`). All traffic goes through `mcpFetch` (the SSRF
// guard, no redirects on POST, the timeout). Never logs a header.
import { Client, ProtocolError, SdkHttpError, StreamableHTTPClientTransport } from "@modelcontextprotocol/client"
import { z } from "zod"
import { eventsAdvertised, UPSTREAM_EVENTS } from "@exp/emcp/upstream-events"
import { McpHttpError, mcpFetch } from "@/lib/emcp/upstream/net"
import { discover, McpOauthError, NoOauthProviderError } from "@/lib/emcp/upstream/oauth-client"

const CLIENT_INFO = { name: `Exponential`, version: `1.0.0` }

/** A failure talking to an upstream: `refused` = it refused the credential
 *  (HTTP 401/403, reconnect), `rpc` = a JSON-RPC error answer, `failed` =
 *  anything else (unreachable, a timeout, a malformed answer). */
export class UpstreamError extends Error {
  constructor(
    readonly kind: `refused` | `rpc` | `failed`,
    message: string,
    readonly code: number | null = null,
    readonly status: number | null = null
  ) {
    super(message)
  }
}

function httpStatusOf(error: unknown): number | null {
  if (error instanceof SdkHttpError) return error.status
  const status = (error as { status?: unknown; data?: { status?: unknown } } | null)?.data?.status
  return typeof status === `number` ? status : null
}

function causeOf(error: unknown): McpHttpError | null {
  for (let e: unknown = error, depth = 0; e && depth < 5; e = (e as { cause?: unknown }).cause, depth++) {
    if (e instanceof McpHttpError) return e
  }
  return null
}

/** Any client failure as an UpstreamError with a sentence safe to show. */
export function upstreamError(error: unknown): UpstreamError {
  if (error instanceof UpstreamError) return error
  const status = httpStatusOf(error)
  if (status === 401 || status === 403) return new UpstreamError(`refused`, `the server refused the credential (HTTP ${status}); reconnect`, null, status)
  if (status !== null) return new UpstreamError(`failed`, `the server answered HTTP ${status}`, null, status)
  if (error instanceof ProtocolError) return new UpstreamError(`rpc`, error.message.slice(0, 300), error.code)
  const transport = causeOf(error)
  if (transport) return new UpstreamError(`failed`, transport.message)
  return new UpstreamError(`failed`, `the connection failed`)
}

/** One connected client of `url` (discover or initialize done), closed after
 *  `fn`, whatever it does. Throws UpstreamError. */
export async function withUpstream<T>(url: string, headers: Record<string, string>, fn: (client: Client) => Promise<T>): Promise<T> {
  const client = new Client(CLIENT_INFO, {
    capabilities: { extensions: { [UPSTREAM_EVENTS.extension]: {} } },
    versionNegotiation: { mode: `auto` },
  })
  const transport = new StreamableHTTPClientTransport(new URL(url), {
    requestInit: { headers },
    fetch: (input, init) => mcpFetch(String(input), init),
  })
  try {
    await client.connect(transport)
  } catch (e) {
    await client.close().catch(() => undefined)
    throw upstreamError(e)
  }
  try {
    return await fn(client)
  } catch (e) {
    throw upstreamError(e)
  } finally {
    // A legacy session is ended by the transport (DELETE); best effort.
    await transport.terminateSession?.().catch(() => undefined)
    await client.close().catch(() => undefined)
  }
}

const anyResult = z.looseObject({})

/** SEP-3415: one `events/*` request to a connected client. Never sent to a
 *  server that does not advertise the extension (§Capability Negotiation). */
export async function eventsRequest(client: Client, method: `events/list` | `events/poll` | `events/subscribe` | `events/unsubscribe`, params: Record<string, unknown>): Promise<Record<string, unknown>> {
  if (!eventsAdvertised(client.getServerCapabilities()).advertised) {
    throw new UpstreamError(`failed`, `the server does not offer MCP events`)
  }
  return (await client.request({ method, params } as never, anyResult)) as Record<string, unknown>
}

/** One tool of an upstream's tools/list, as Settings › MCP lists it. */
export interface UpstreamToolRow {
  name: string
  title: string
  blurb: string
}

const MAX_TOOL_PAGES = 5

/** A tools/list entry → its row: the title (`title`, else
 *  `annotations.title`, else the name) and the description's first line. */
export function upstreamToolRow(tool: unknown): UpstreamToolRow | null {
  if (!tool || typeof tool !== `object`) return null
  const t = tool as { name?: unknown; title?: unknown; description?: unknown; annotations?: { title?: unknown } }
  if (typeof t.name !== `string` || !t.name) return null
  const title =
    typeof t.title === `string` && t.title.trim()
      ? t.title.trim()
      : typeof t.annotations?.title === `string` && t.annotations.title.trim()
        ? t.annotations.title.trim()
        : t.name
  const blurb = typeof t.description === `string` ? (t.description.trim().split(/\r?\n/)[0] ?? ``).slice(0, 300) : ``
  return { name: t.name, title, blurb }
}

/** connect → tools/list with `headers`. */
export async function testMcpServer(
  url: string,
  headers: Record<string, string>
): Promise<{ ok: boolean; tools: number | null; error: string | null }> {
  const listed = await listMcpServerTools(url, headers)
  return { ok: listed.ok, tools: listed.tools?.length ?? null, error: listed.error }
}

/** connect → tools/list (every page, up to five) with `headers`: the
 *  server's tools as rows. */
export async function listMcpServerTools(
  url: string,
  headers: Record<string, string>
): Promise<{ ok: boolean; tools: UpstreamToolRow[] | null; error: string | null }> {
  try {
    const rows = await withUpstream(url, headers, async (client) => {
      const out: UpstreamToolRow[] = []
      let cursor: string | undefined
      for (let page = 0; page < MAX_TOOL_PAGES; page++) {
        const list = await client.listTools(cursor ? { cursor } : undefined, { cacheMode: `bypass` })
        for (const tool of list.tools) {
          const row = upstreamToolRow(tool)
          if (row) out.push(row)
        }
        cursor = list.nextCursor || undefined
        if (!cursor) break
      }
      return out
    })
    return { ok: true, tools: rows, error: null }
  } catch (e) {
    return { ok: false, tools: null, error: upstreamError(e).message }
  }
}

/** A lowercase name from the URL's host: `mcp.linear.app` → `linear`. */
export function suggestedServerName(url: string): string {
  let host: string
  try {
    host = new URL(url).hostname.toLowerCase()
  } catch {
    return `server`
  }
  const labels = host.split(`.`).filter(Boolean)
  while (labels.length > 2 && [`mcp`, `api`, `www`, `app`].includes(labels[0]!)) {
    labels.shift()
  }
  const pick = labels.length >= 2 ? labels[labels.length - 2]! : (labels[0] ?? `server`)
  return pick.replace(/[^a-z0-9-]/g, ``).slice(0, 64) || `server`
}

export interface ProbeResult {
  url: string
  suggestedName: string
  auth: `oauth` | `none`
  reachable: boolean
  error: string | null
  scopes: string[]
}

/** What an http URL needs: an unauthenticated `server/discover` (2026-07-28)
 * or, for an older server, `initialize` that succeeds = `none`; a 401/403
 * with OAuth metadata = `oauth` (+ the advertised scopes). */
export async function probeMcpServer(rawUrl: string): Promise<ProbeResult> {
  const url = rawUrl.trim()
  const result: ProbeResult = {
    url,
    suggestedName: suggestedServerName(url),
    auth: `none`,
    reachable: false,
    error: null,
    scopes: [],
  }
  let status: number | null = null
  try {
    await withUpstream(url, {}, async () => undefined)
    status = 200
  } catch (e) {
    const error = upstreamError(e)
    // A JSON-RPC answer means it is there and needs no credential.
    if (error.kind === `failed` && error.status === null) {
      result.error = error.message
      return result
    }
    status = error.status ?? 200
  }
  result.reachable = true
  if (status >= 200 && status < 300) return result
  if (status !== 401 && status !== 403) {
    result.error = `the server answered HTTP ${status}`
    return result
  }
  try {
    const discovery = await discover(url)
    result.auth = `oauth`
    result.scopes = discovery.scopesSupported.slice(0, 16)
  } catch (e) {
    // A provider that can't be used has its own reason.
    result.error =
      e instanceof McpOauthError && !(e instanceof NoOauthProviderError)
        ? e.message
        : `the server needs authentication but advertises no OAuth sign-in; add it with a secret header instead`
  }
  return result
}

/** #VAPP-181: one upstream tool call, as an app tool's broker makes it. */
export type UpstreamCall =
  | { ok: true; annotations: Record<string, unknown> | null; result: Record<string, unknown> }
  /** `refused` = the server refused the credential (reconnect), `noTool` =
   *  it lists no such tool, `failed` = anything else (unreachable, an
   *  error answer, a timeout). */
  | { ok: false; reason: `refused` | `noTool` | `failed`; error: string }

const TOOL_LIST_PAGES = 10

/** connect → tools/list (the tool's live annotations, which `check` may
 * veto before anything runs) → tools/call (an `input_required` answer is
 * retried by the client, §Multi Round-Trip Requests). */
export async function callUpstreamTool(
  url: string,
  headers: Record<string, string>,
  tool: string,
  args: Record<string, unknown>,
  check: (annotations: Record<string, unknown> | null) => string | null
): Promise<UpstreamCall | { ok: false; reason: `vetoed`; error: string }> {
  try {
    return await withUpstream(url, headers, async (client) => {
      let found: Record<string, unknown> | null = null
      let cursor: string | undefined
      for (let page = 0; page < TOOL_LIST_PAGES && !found; page++) {
        const list = await client.listTools(cursor ? { cursor } : undefined, { cacheMode: `bypass` })
        found = (list.tools.find((t) => t.name === tool) as Record<string, unknown> | undefined) ?? null
        cursor = list.nextCursor || undefined
        if (!cursor) break
      }
      if (!found) return { ok: false as const, reason: `noTool` as const, error: `the server lists no tool ${tool}` }
      const annotations = found.annotations && typeof found.annotations === `object` ? (found.annotations as Record<string, unknown>) : null
      const vetoed = check(annotations)
      if (vetoed) return { ok: false as const, reason: `vetoed` as const, error: vetoed }
      const result = (await client.callTool({ name: tool, arguments: args })) as Record<string, unknown>
      return { ok: true as const, annotations, result }
    })
  } catch (e) {
    const error = upstreamError(e)
    return { ok: false, reason: error.kind === `refused` ? `refused` : `failed`, error: error.message }
  }
}
