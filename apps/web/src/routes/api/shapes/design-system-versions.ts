import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { DESIGN_SYSTEM_VERSION_COLUMNS } from "@/lib/shape-columns"

// #EXP-2328: a design system's published versions (immutable), member-only
// by `team_id`. The allowlist EXCLUDES `document`: tRPC `designSystems.get`
// and MCP `exponential_design_systems {op: "get"}` read a version's body.
export const Route = createFileRoute(`/api/shapes/design-system-versions`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `design_system_versions`,
        columns: [...DESIGN_SYSTEM_VERSION_COLUMNS],
        getWhere: async (userId) => buildWhereClause(`team_id`, userId ? await getUserTeamIds(userId) : []),
      }),
    },
  },
})
