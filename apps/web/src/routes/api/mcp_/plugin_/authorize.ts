import { createFileRoute } from "@tanstack/react-router"
import { pluginAuthorizeRedirect } from "@/lib/emcp/plugin/authorize"

// #EXP-1153: the plugin's authorization URL (integrations/chatgpt/mcp.json).
// It forwards to the provider's own authorize with `resource` pinned to the
// plugin's endpoint, so every sign-in started from the plugin mints a token
// that works there only, whether or not the client names a resource itself.
export const Route = createFileRoute(`/api/mcp_/plugin_/authorize`)({
  server: {
    handlers: {
      GET: ({ request }) => pluginAuthorizeRedirect(request),
    },
  },
})
