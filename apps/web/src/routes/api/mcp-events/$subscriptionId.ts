import { createFileRoute } from "@tanstack/react-router"
import { errorToResponse } from "@/lib/http-errors"
import { handleUpstreamWebhook } from "@/lib/emcp/upstream/events"

// #EXP-2680 (event core P5, @exp/emcp upstream.json `events`): the ingress of
// an upstream MCP server's webhook deliveries (SEP-3415 §Webhook-Based
// Delivery): a Standard Webhooks signed event, gap, terminated or
// verification body for one `mcp_event_subscriptions` row.
export const Route = createFileRoute(`/api/mcp-events/$subscriptionId`)({
  server: {
    handlers: {
      POST: async ({ request, params }) => {
        try {
          return await handleUpstreamWebhook(request, params.subscriptionId)
        } catch (error) {
          return errorToResponse(error, request)
        }
      },
    },
  },
})
