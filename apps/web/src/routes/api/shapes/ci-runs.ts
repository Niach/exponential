import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { CI_RUN_COLUMNS } from "@/lib/shape-columns"

// #EXP-1617: eCode's CI runs (and, #EXP-2172, GitHub Actions runs), member-only by `team_id`. Every column is
// display data (the run page, the repo's Runs tab).
export const Route = createFileRoute(`/api/shapes/ci-runs`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `ci_runs`,
        columns: CI_RUN_COLUMNS,
        getWhere: async (userId) => {
          const teamIds = userId ? await getUserTeamIds(userId) : []
          return buildWhereClause(`team_id`, teamIds)
        },
      }),
    },
  },
})
