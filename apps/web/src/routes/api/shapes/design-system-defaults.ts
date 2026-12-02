import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"

// #EXP-2328: the team default (`repository_id` null) and each repository's
// override (inherit | pinned | none), member-only by `team_id`.
export const DESIGN_SYSTEM_DEFAULT_COLUMNS = [
  `id`,
  `team_id`,
  `repository_id`,
  `state`,
  `design_system_id`,
  `version_id`,
  `set_by_id`,
  `created_at`,
  `updated_at`,
] as const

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
