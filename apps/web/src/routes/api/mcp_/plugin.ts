import { createFileRoute } from "@tanstack/react-router"
import { serveMcp } from "@/lib/emcp/gate"
import { pluginToolProvider } from "@/lib/emcp/plugin/server"

const methodNotAllowed = () =>
  new Response(
    JSON.stringify({ jsonrpc: `2.0`, error: { code: -32000, message: `Use POST /api/mcp/plugin` }, id: null }),
    { status: 405, headers: { "content-type": `application/json`, allow: `POST` } }
  )

// #EXP-1153: the endpoint of Exponential's ChatGPT/Codex plugin: the same
// gate as /api/mcp (credentials, grant, audit) with the plugin's small fixed
// tool set as its provider (lib/emcp/plugin).
export const Route = createFileRoute(`/api/mcp_/plugin`)({
  server: {
    handlers: {
      POST: ({ request }) => serveMcp(request, pluginToolProvider),
      GET: methodNotAllowed,
      DELETE: methodNotAllowed,
    },
  },
})
