import fixture from "../fixtures-runtime/team-leave.json" with { type: "json" }

// #FEED-328 (fixtures/team-leave.json): what a client drops, and where it
// lands, when the viewer leaves a team. TS reference; desktop
// domain::team_leave, iOS ExpCore TeamLeave.swift and Android
// domain/TeamLeave.kt replay `dropCases`.

export const TEAM_LEAVE_LANDING = fixture.landing
export const TEAM_LEAVE_FAILURE = fixture.failure

export type SyncedTable = { name: string; columns: readonly string[] }
export type TeamLeaveDrop = { table: string; column: string }

/**
 * The local rows a left team takes with it: the `teams` row by `id`, and in
 * every other synced table with a `team_id` column, the team's rows by
 * `team_id`. Input order kept; other tables wait for the refetch.
 */
export function teamLeaveDrops(tables: readonly SyncedTable[]): TeamLeaveDrop[] {
  const drops: TeamLeaveDrop[] = []
  for (const table of tables) {
    if (table.name === `teams`) drops.push({ table: `teams`, column: `id` })
    else if (table.columns.includes(`team_id`)) drops.push({ table: table.name, column: `team_id` })
  }
  return drops
}
