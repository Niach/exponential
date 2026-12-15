// #EXP-2767 (renames.json ALIASES): an issue identifier written under a
// board's PREVIOUS prefix (`CHRM-4` after Charm became ARCP) names the issue
// of that number on the board that held the prefix. The one SQL predicate
// every server lookup by identifier uses; a team never lets two boards hold
// one prefix now or before (boards.create/update), so an alias names one
// board per team, and the exact identifier wins the ordering
// (`identifierExactFirst`).
import { and, inArray, or, sql, type SQL } from "drizzle-orm"
import { currentIdentifier, type PrefixHolder } from "@exp/domain-contract/renames"
import { boards, issues } from "@/db/schema"

const IDENTIFIER_RE = /^([A-Z][A-Z0-9]*)-(\d+)$/

/** `issues` rows named by `identifier` (any case), current or aliased. */
export function identifierMatch(identifier: string): SQL {
  return identifiersMatch([identifier])
}

/** `issues` rows named by any of `identifiers`, current or aliased. */
export function identifiersMatch(identifiers: readonly string[]): SQL {
  const upper = [...new Set(identifiers.map((identifier) => identifier.toUpperCase()))]
  if (upper.length === 0) return sql`false`
  const aliased: SQL[] = []
  for (const identifier of upper) {
    const match = IDENTIFIER_RE.exec(identifier)
    if (!match) continue
    const number = Number(match[2])
    if (!Number.isSafeInteger(number) || number > 2_147_483_647) continue
    aliased.push(
      sql`(${issues.number} = ${number} AND ${issues.boardId} IN (SELECT ${boards.id} FROM ${boards} WHERE ${match[1]} = ANY(${boards.previousPrefixes})))`
    )
  }
  return or(inArray(issues.identifier, upper), ...aliased)!
}

/** ORDER BY term: the row holding the identifier now before an alias's. */
export function identifierExactFirst(identifier: string): SQL {
  return sql`(${issues.identifier} = ${identifier.toUpperCase()}) DESC`
}

/** Each identifier (UPPERCASED) → the identifiers it may name in `teamIds`:
 *  itself first, then its renames.json `currentIdentifier` in each team
 *  whose boards went by its prefix. For lookups that match rows back to the
 *  identifier they were asked by. */
export async function identifierCandidates(
  database: Pick<typeof import("@/db/connection").db, `select`>,
  teamIds: readonly string[],
  identifiers: readonly string[]
): Promise<Map<string, string[]>> {
  const upper = [...new Set(identifiers.map((identifier) => identifier.toUpperCase()))]
  const out = new Map(upper.map((identifier) => [identifier, [identifier]]))
  const prefixes = [...new Set(upper.flatMap((identifier) => IDENTIFIER_RE.exec(identifier)?.[1] ?? []))]
  if (prefixes.length === 0 || teamIds.length === 0) return out
  const rows = await database
    .select({ teamId: boards.teamId, prefix: boards.prefix, previousPrefixes: boards.previousPrefixes })
    .from(boards)
    .where(and(inArray(boards.teamId, [...teamIds]), sql`${boards.previousPrefixes} && ${sql.param(prefixes)}::text[]`))
  if (rows.length === 0) return out
  const byTeam = new Map<string, PrefixHolder[]>()
  for (const row of rows) byTeam.set(row.teamId, [...(byTeam.get(row.teamId) ?? []), row])
  for (const [identifier, list] of out) {
    for (const teamBoards of byTeam.values()) {
      const current = currentIdentifier(identifier, teamBoards)
      if (!list.includes(current)) list.push(current)
    }
  }
  return out
}
