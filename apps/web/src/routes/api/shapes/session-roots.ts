import { createFileRoute } from "@tanstack/react-router"
import {
  andClauses,
  buildSessionVisibleWhere,
  getUserTeamIds,
} from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { SESSION_COLUMNS } from "@/lib/shape-columns"

// #EXP-2744: the session tree's ROOTS (chats, agent conversations), synced
// whole and kept on disk; the children (most rows on a busy team: ~4,850 of
// ~5,750 on prod, 2026-12-13) load from `sessions` on demand: the live ones
// at start, a tree when its chat opens. `parent_id` never changes on a row,
// so no row ever moves out of this shape. Same visibility and columns as
// `sessions`.
export const Route = createFileRoute(`/api/shapes/session-roots`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `sessions`,
        columns: SESSION_COLUMNS,
        getWhere: async (userId) => {
          const teamIds = userId ? await getUserTeamIds(userId) : []
          return andClauses(buildSessionVisibleWhere(teamIds, userId, `user_id`), `"parent_id" IS NULL`)
        },
      }),
    },
  },
})
