import { createFileRoute } from "@tanstack/react-router"
import {
  andClauses,
  buildArrayOverlapClause,
  getUserTeamIds,
  orClauses,
  sqlStringLiteral,
} from "@/lib/team-membership"
import { createShapeRouteHandler } from "@/lib/shape-route"

// #EXP-2363 (fixtures/cloud-device.json): the member's cloud device, the
// 36th shape. Member-only: the owner's row, and a row whose devices row is
// shared with one of the caller's teams (the trigger-maintained
// `shared_team_ids` mirror, the device_worktrees precedent: identity rotates
// only on team-membership changes). A deleted device drops out by the static
// where. The allowlist keeps the server's columns behind it: `host_id` (which
// box), `flags` (abuse + operator flags), `vm_state` (the host's report) and
// the `shared_team_ids` filter mirror. Checked against the schema by
// `shape-columns.test.ts`.
export const CLOUD_DEVICE_COLUMNS = [
  `id`,
  `user_id`,
  `device_row_id`,
  `tier`,
  `state`,
  `queued`,
  `step`,
  `image_version`,
  `period_start`,
  `active_seconds`,
  `egress_bytes`,
  `disk_bytes`,
  `last_active_at`,
  `created_at`,
  `updated_at`,
] as const

export const Route = createFileRoute(`/api/shapes/cloud-devices`)({
  server: {
    handlers: {
      GET: createShapeRouteHandler({
        table: `cloud_devices`,
        requireAuth: true,
        columns: [...CLOUD_DEVICE_COLUMNS],
        getWhere: async (userId) => {
          if (!userId) return null
          const teamIds = await getUserTeamIds(userId)
          return andClauses(
            `"state" <> 'deleted'`,
            orClauses(`"user_id" = ${sqlStringLiteral(userId)}`, buildArrayOverlapClause(`shared_team_ids`, teamIds))
          )
        },
      }),
    },
  },
})
