import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { DESIGN_SYSTEM_DEFAULT_COLUMNS } from "@/lib/shape-columns"

// #EXP-2328: the team default (`repository_id` null) and each repository's
// override (inherit | pinned | none), member-only by `team_id`.
export const Route = createFileRoute(`/api/shapes/design-system-defaults`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `design_system_defaults`,
        columns: [...DESIGN_SYSTEM_DEFAULT_COLUMNS],
        getWhere: async (userId) => buildWhereClause(`team_id`, userId ? await getUserTeamIds(userId) : []),
      }),
    },
  },
})
