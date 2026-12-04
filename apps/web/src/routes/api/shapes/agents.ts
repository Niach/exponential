import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { AGENT_COLUMNS } from "@/lib/shape-columns"

// NEW-2: the team's agent DEFINITIONS (Settings → Agents, the Agents page,
// the composer's agent pick). Team-scoped, member-visible. SERVER-ONLY,
// behind the allowlist: `instructions` (tRPC `agents.get`) and the
// trigger bookkeeping `trigger_state`.
export const Route = createFileRoute(`/api/shapes/agents`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `agents`,
        columns: AGENT_COLUMNS,
        getWhere: async (userId) => {
          if (userId) {
            const teamIds = await getUserTeamIds(userId)
            return buildWhereClause(`team_id`, teamIds)
          }
          return buildWhereClause(`id`, [])
        },
      }),
    },
  },
})
