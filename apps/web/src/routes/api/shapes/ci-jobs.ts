import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { andClauses, buildCiJobsRecentClause } from "@/lib/auth/shape-where"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { CI_JOB_COLUMNS } from "@/lib/shape-columns"
import { capCiJobsShapeBody } from "@/lib/ci/sync-cap"

// #EXP-1617: eCode's CI jobs, member-only by `team_id`. Server-only and
// outside this list: `spec` (scripts, env, secret names), the job token's
// hash, the dispatch/beat stamps, the queued flag and the log chunk index.
// The log itself is never synced (`ci.log` reads it on demand).
// #EXP-2722: only open jobs + those completed in the last 24–30 h
// (`buildCiJobsRecentClause`): the whole table crashed Android on start.
// #ERR-52: each row's JSON columns are capped at 64 KiB (`lib/ci/sync-cap`):
// one 2 MB+ row crashed Android's run page. `ci.jobSteps` reads all steps.
export const Route = createFileRoute(`/api/shapes/ci-jobs`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `ci_jobs`,
        columns: CI_JOB_COLUMNS,
        transformBody: capCiJobsShapeBody,
        getWhere: async (userId) => {
          const teamIds = userId ? await getUserTeamIds(userId) : []
          return andClauses(buildWhereClause(`team_id`, teamIds), buildCiJobsRecentClause())
        },
      }),
    },
  },
})
