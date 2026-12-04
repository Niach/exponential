import { createFileRoute } from "@tanstack/react-router"
import { buildWhereClause, getUserTeamIds } from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { andClauses } from "@/lib/auth/shape-where"
import { appShapeRules, hiddenAppsClause } from "@/lib/apps/records-shape"
import { APP_COLUMNS } from "@/lib/shape-columns"

// VAPP-110: the team's APPS. Member-only, team-scoped, `deleted_at` is the
// trash mirror (clients hide trashed rows). eApps V1 (#VAPP-210): the
// PUBLISHED `package` and the head's `draft_package` (while ahead) ride
// along: members run the first, the editor's live preview repaints from the
// second on every upsert (each capped by contract `apps.packageMaxBytes`).
export const Route = createFileRoute(`/api/shapes/apps`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `apps`,
        columns: APP_COLUMNS,
        getWhere: async (userId) => {
          if (userId) {
            const teamIds = await getUserTeamIds(userId)
            // eApps R3: an app at access none is hidden.
            const hidden = hiddenAppsClause(`id`, await appShapeRules(userId, teamIds))
            return hidden ? andClauses(buildWhereClause(`team_id`, teamIds), hidden) : buildWhereClause(`team_id`, teamIds)
          }
          return buildWhereClause(`id`, [])
        },
      }),
    },
  },
})
