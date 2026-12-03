// #EXP-2277 (team-setup.json PEOPLE): the suggestion ranking, pure.
import { TEAM_SETUP } from "@exp/domain-contract/team-setup"

export type SetupPerson = { userId: string; name: string; email: string; image: string | null; teams: string[] }

/** Members of the caller's other teams, grouped per person, minus `exclude`
 * (user ids and lowercased emails), most shared teams first, then by name. */
export function rankSetupPeople(rows: Array<{ userId: string; name: string; email: string; image: string | null; team: string }>, exclude: Set<string>): SetupPerson[] {
  const byUser = new Map<string, SetupPerson>()
  for (const row of rows) {
    if (exclude.has(row.userId) || exclude.has(row.email.toLowerCase())) continue
    const person = byUser.get(row.userId) ?? { userId: row.userId, name: row.name, email: row.email, image: row.image, teams: [] }
    if (!person.teams.includes(row.team)) person.teams.push(row.team)
    byUser.set(row.userId, person)
  }
  return [...byUser.values()]
    .map((p) => ({ ...p, teams: p.teams.sort((a, b) => a.localeCompare(b)) }))
    .sort((a, b) => b.teams.length - a.teams.length || a.name.localeCompare(b.name))
    .slice(0, TEAM_SETUP.maxSuggestions)
}

