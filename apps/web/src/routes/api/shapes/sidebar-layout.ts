import { createFileRoute } from "@tanstack/react-router"
import { sqlStringLiteral } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { SIDEBAR_LAYOUT_COLUMNS } from "@/lib/shape-columns"

// #EXP-1832 (fixture `sidebar-folders.json`): the caller's own sidebar layout
// (folders + the order of their boards, agents and apps). Like the
// drafts, the where clause is the fully STATIC `user_id = me`: never
// anonymous, never team- or trash-scoped (a row only places a target the
// client already resolves from the member-only boards / agents / apps
// shapes; one that never resolves is skipped).
// The synced columns: SIDEBAR_LAYOUT_COLUMNS (lib/shape-columns.ts), checked
// against the schema by `shape-columns.test.ts`.
export const Route = createFileRoute(`/api/shapes/sidebar-layout`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `sidebar_layout`,
        requireAuth: true,
        columns: [...SIDEBAR_LAYOUT_COLUMNS],
        getWhere: async (userId) => {
          if (!userId) return null
          return `"user_id" = ${sqlStringLiteral(userId)}`
        },
      }),
    },
  },
})
