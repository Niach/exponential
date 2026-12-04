import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getMemberTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { TEAM_COLUMNS } from "@/lib/shape-columns"

// Server-pinned column allowlist (clients cannot widen it). These are exactly
// the columns every native client stores. Pinning keeps server-only columns
// (e.g. `comp_tier`) off the wire — an unallowlisted synced column bricks
// native sync loops.
export const Route = createFileRoute(`/api/shapes/teams`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `teams`,
        columns: TEAM_COLUMNS,
        getWhere: async (userId) => {
          // #EXP-1720: joined teams only: a personal team never syncs (it
          // would show in every switcher, shipped clients included).
          const teamIds = userId ? await getMemberTeamIds(userId) : []
          return buildWhereClause(`id`, teamIds)
        },
      }),
    },
  },
})
