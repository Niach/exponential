import type { Team } from "@/db/schema"

// EXP-1186: lists that read every member team group one band per team, in
// this order. #EXP-2782: there is no active team, so nothing here narrows
// to one.

/** The canonical team order the per-team bands follow: name, then id. */
export function compareTeams(
  left: Pick<Team, `id` | `name`>,
  right: Pick<Team, `id` | `name`>
): number {
  const byName = left.name.localeCompare(right.name)
  if (byName !== 0) return byName
  return left.id < right.id ? -1 : left.id > right.id ? 1 : 0
}
