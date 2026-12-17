import { afterEach, describe, expect, it, vi } from "vitest"
import { McpServer } from "@modelcontextprotocol/server"
import { createJsonMcpHandler } from "@/lib/emcp/gate"

// #EXP-2867: the SDK's JSON-mode warning came once per MCP request (595k
// GlitchTip log rows a day). It is logged once per process; any other
// warning passes, and console.warn is restored.
describe(`createJsonMcpHandler`, () => {
  afterEach(() => vi.restoreAllMocks())

  it(`logs the JSON-mode warning at most once and restores console.warn`, async () => {
    const spy = vi.spyOn(console, `warn`).mockImplementation(() => {})
    const before = console.warn
    for (let i = 0; i < 5; i += 1) {
      const handler = createJsonMcpHandler(new McpServer({ name: `t`, version: `1` }))
      expect(typeof handler.fetch).toBe(`function`)
      await handler.close().catch(() => {})
    }
    expect(console.warn).toBe(before)
    const json = spy.mock.calls.filter((args) => String(args[0]).startsWith(`responseMode: 'json' drops`))
    expect(json.length).toBeLessThanOrEqual(1)
    console.warn(`other`)
    expect(spy).toHaveBeenLastCalledWith(`other`)
  })
})
