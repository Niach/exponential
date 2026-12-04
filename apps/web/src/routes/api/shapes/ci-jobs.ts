import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { CI_JOB_COLUMNS } from "@/lib/shape-columns"

// #EXP-1617: eCode's CI jobs, member-only by `team_id`. Server-only and
// outside this list: `spec` (scripts, env, secret names), the job token's
// hash, the dispatch/beat stamps, the queued flag and the log chunk index.
// The log itself is never synced (`ci.log` reads it on demand).
export const Route = createFileRoute(`/api/shapes/ci-jobs`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `ci_jobs`,
        columns: CI_JOB_COLUMNS,
        getWhere: async (userId) => {
          const teamIds = userId ? await getUserTeamIds(userId) : []
          return buildWhereClause(`team_id`, teamIds)
        },
      }),
    },
  },
})
