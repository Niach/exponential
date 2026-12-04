import { createFileRoute } from "@tanstack/react-router"
import {
  andClauses,
  buildTeamScopedChildWhere,
  getUserTeamIds,
} from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { ATTACHMENT_COLUMNS } from "@/lib/shape-columns"

// Server-pinned column allowlist — excludes the `board_deleted_at` trash
// mirror (REV2-5) and the `board_archived_at` archive mirror (EXP-500), both
// server-only (the where clause filters on them), and `draft_id` (EXP-878:
// draft-owned rows never sync, see the where clause).
export const Route = createFileRoute(`/api/shapes/attachments`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `attachments`,
        columns: ATTACHMENT_COLUMNS,
        getWhere: async (userId) => {
          // Members: team-scoped + trash-aware (REV2-5) — a trashed board's
          // attachments still drop out of sync for the 48h trash window via
          // the static board_deleted_at predicate. Anonymous:
          // impossible-match sentinel.
          // EXP-878: draft-owned rows (`draft_id` set, `issue_id` NULL)
          // are private to their author and served via tRPC
          // `issueDrafts.listAttachments`; they never ride the shape, so the
          // natives' non-optional `issueId` keeps holding.
          const teamIds = userId ? await getUserTeamIds(userId) : []
          return andClauses(
            buildTeamScopedChildWhere(teamIds),
            `"issue_id" IS NOT NULL`
          )
        },
      }),
    },
  },
})
