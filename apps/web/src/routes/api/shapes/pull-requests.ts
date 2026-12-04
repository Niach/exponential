import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { PULL_REQUEST_COLUMNS } from "@/lib/shape-columns"

// EXP-1291 — every PR of the member's teams (the PR state that left
// `issues`). Team-visible: an issue's PR badge is team data, a private
// chat's PR included (GitHub shows it anyway). Every column syncs but
// FEED-160's `provider_updated_at` (the webhook's draft guard, server-only),
// `not_run` and EXP-1709's `merge_ready_at` / `merge_approved_at`.
export const Route = createFileRoute(`/api/shapes/pull-requests`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `pull_requests`,
        columns: PULL_REQUEST_COLUMNS,
        getWhere: async (userId) => {
          const teamIds = userId ? await getUserTeamIds(userId) : []
          return buildWhereClause(`team_id`, teamIds)
        },
      }),
    },
  },
})
