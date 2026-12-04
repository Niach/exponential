import { createFileRoute } from "@tanstack/react-router"
import {
  buildTeamScopedChildWhere,
  getUserTeamIds,
} from "@/lib/team-membership"
import { andClauses } from "@/lib/auth/shape-where"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { ISSUE_COLUMNS } from "@/lib/shape-columns"

// Server-pinned column allowlist (clients cannot widen it). Excludes the
// scoping columns `team_id` + `board_deleted_at` (REV2-5) +
// `board_archived_at` (EXP-500) + the issue trash `deleted_at` /
// `deleted_by` / `deleted_by_agent_id` (#EXP-1797) — server-only
// bookkeeping the where clause filters on (Electric evaluates `where`
// server-side, so a shape may filter on a column its allowlist excludes);
// native schemas don't carry them.
// The list is ISSUE_COLUMNS in lib/shape-columns.ts; the EXP-707 parity gate
// (lib/emcp/api-conventions.test.ts) keeps lib/issue-columns.ts its camelCase mirror.
export const Route = createFileRoute(`/api/shapes/issues`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `issues`,
        columns: ISSUE_COLUMNS,
        getWhere: async (userId) => {
          // Members: team-scoped + trash-aware via the static
          // board_deleted_at predicate (REV2-5 — stable across board
          // create/trash). Anonymous: the empty team list yields the
          // impossible-match sentinel.
          // #EXP-1797: a trashed issue (its own deleted_at) leaves every
          // client; restore brings it back (issue-lifecycle.json `trash`).
          const teamIds = userId ? await getUserTeamIds(userId) : []
          return andClauses(buildTeamScopedChildWhere(teamIds), `"deleted_at" IS NULL`)
        },
      }),
    },
  },
})
