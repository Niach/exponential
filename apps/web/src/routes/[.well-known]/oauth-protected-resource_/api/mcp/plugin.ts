import { createFileRoute } from "@tanstack/react-router"
import { protectedResourceResponse } from "@/lib/auth/mcp-metadata"
import { mcpPluginResource } from "@/lib/auth/mcp-oauth-config"

// #EXP-1153: RFC 9728 metadata of the plugin's endpoint. The same
// authorization server and consent as `/api/mcp`; `resource` names
// `/api/mcp/plugin`, so the token ChatGPT/Codex gets works there only.
export const Route = createFileRoute(`/.well-known/oauth-protected-resource_/api/mcp/plugin`)({
  server: {
    handlers: {
      GET: () => protectedResourceResponse(mcpPluginResource()),
    },
  },
})
