// #EXP-2680: the server's MCP client speaks 2026-07-28 to a modern server
// (server/discover, the per-request `_meta` envelope + headers, no
// session) and asks `events/*` only of a server that advertises them.
import { afterEach, describe, expect, it, vi } from "vitest"
import { eventsRequest, listMcpServerTools, probeMcpServer, withUpstream } from "@/lib/emcp/upstream/mcp-client"
import { EVENTS_URL, fakeEventsServer, fakeProvider, MCP_URL } from "@/lib/emcp/upstream/test-provider"

afterEach(() => vi.unstubAllGlobals())

describe(`mcp-client on MCP 2026-07-28`, () => {
  it(`discovers, then lists tools with the per-request envelope and no session`, async () => {
    const server = fakeEventsServer()
    vi.stubGlobal(`fetch`, server.fetch)
    await expect(listMcpServerTools(EVENTS_URL, { Authorization: `Bearer k` })).resolves.toEqual({
      ok: true,
      tools: [{ name: `t0`, title: `t0`, blurb: `` }],
      error: null,
    })
    expect(server.requests.map((r) => r.body.method)).toEqual([`server/discover`, `tools/list`])
    const list = server.requests[1]!
    expect(list.headers.get(`mcp-protocol-version`)).toBe(`2026-07-28`)
    expect(list.headers.get(`mcp-method`)).toBe(`tools/list`)
    expect(list.headers.get(`mcp-session-id`)).toBeNull()
    expect(list.headers.get(`authorization`)).toBe(`Bearer k`)
    const meta = (list.body.params as { _meta: Record<string, unknown> })._meta
    expect(meta[`io.modelcontextprotocol/protocolVersion`]).toBe(`2026-07-28`)
    expect(meta[`io.modelcontextprotocol/clientCapabilities`]).toMatchObject({ extensions: { "io.modelcontextprotocol/events": {} } })
  })

  it(`sends events/* only to a server that advertises the extension`, async () => {
    const quiet = fakeEventsServer({ events: false })
    vi.stubGlobal(`fetch`, quiet.fetch)
    await expect(withUpstream(EVENTS_URL, {}, (client) => eventsRequest(client, `events/list`, {}))).rejects.toThrow(`does not offer MCP events`)
    expect(quiet.requests.map((r) => r.body.method)).toEqual([`server/discover`])

    const server = fakeEventsServer()
    vi.stubGlobal(`fetch`, server.fetch)
    const list = await withUpstream(EVENTS_URL, {}, (client) => eventsRequest(client, `events/list`, {}))
    expect((list.events as { name: string }[]).map((e) => e.name)).toEqual([`issue.created`])
  })
})

describe(`a server that asks for a sign-in`, () => {
  const probed = async (provider: Parameters<typeof fakeProvider>[0]) => {
    vi.stubGlobal(`fetch`, fakeProvider(provider).fetch)
    return probeMcpServer(MCP_URL)
  }

  it(`says why its provider can't be used`, async () => {
    expect(await probed({})).toMatchObject({ auth: `oauth`, error: null })
    expect(await probed({ metadata: { authorization_endpoint: `https://login.other.com/a` } })).toMatchObject({
      auth: `none`,
      error: expect.stringContaining(`different providers`),
    })
  })
})
