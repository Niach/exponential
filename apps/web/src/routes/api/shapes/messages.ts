import { createFileRoute } from "@tanstack/react-router"
import {
  buildSessionVisibleWhere,
  getUserTeamIds,
} from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { MESSAGE_COLUMNS } from "@/lib/shape-columns"

// EXP-1291 — the Conversation (people, the agent's turn replies, cards) of
// every visible session. A device also delivers queued person messages off
// it (`consumed_at IS NULL`). The visibility mirrors stay server-only.
export const Route = createFileRoute(`/api/shapes/messages`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `messages`,
        columns: MESSAGE_COLUMNS,
        // #EXP-1380: the web loads a chat's messages when it opens.
        subsets: true,
        getWhere: async (userId) => {
          const teamIds = userId ? await getUserTeamIds(userId) : []
          return buildSessionVisibleWhere(teamIds, userId, `owner_id`)
        },
      }),
    },
  },
})
