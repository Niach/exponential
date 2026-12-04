import { createFileRoute } from "@tanstack/react-router"
import {
  buildSessionVisibleWhere,
  getUserTeamIds,
} from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { SESSION_COLUMNS } from "@/lib/shape-columns"

// EXP-1291/NEW-1/NEW-2 — the session tree (chats, agent conversations
// and their sub-sessions). ONE visibility rule: `shared OR user_id = me`
// inside the member's teams. A device picks up its `queued` rows from this
// shape (the DB is the bus). SERVER-ONLY, behind the allowlist:
// `mcp_server_ids` and `wake_on`. NEW-2 adds `agent_id`.
export const Route = createFileRoute(`/api/shapes/sessions`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `sessions`,
        columns: SESSION_COLUMNS,
        getWhere: async (userId) => {
          const teamIds = userId ? await getUserTeamIds(userId) : []
          return buildSessionVisibleWhere(teamIds, userId, `user_id`)
        },
      }),
    },
  },
})
