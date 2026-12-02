import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"

// #EXP-2328 (fixtures/design-systems.json): the team's DESIGN SYSTEMS,
// member-only by `team_id`. The draft document rides along (≤ 64 KB, one
// per system) so an editor's live preview follows every edit; published
// documents stay behind `design_system_versions` (on demand).
export const DESIGN_SYSTEM_COLUMNS = [
  `id`,
  `team_id`,
  `name`,
  `description`,
  `draft`,
  `revision`,
  `published_version`,
  `created_by_id`,
  `updated_by_id`,
  `created_at`,
  `updated_at`,
] as const

export const Route = createFileRoute(`/api/shapes/design-systems`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `design_systems`,
        columns: [...DESIGN_SYSTEM_COLUMNS],
        getWhere: async (userId) => buildWhereClause(`team_id`, userId ? await getUserTeamIds(userId) : []),
      }),
    },
  },
})
