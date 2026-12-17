// #EXP-2592 (packages/emcp/fixtures/ids.json): an argument that requires a
// UUID also takes the friendly ids an agent actually has: a short id
// (`d634c614`), `owner/name`, a board prefix, `EXP-123`. Resolved within the
// caller's teams BEFORE the call validates, so the op only ever sees a UUID.
import { and, gte, inArray, lte, sql } from "drizzle-orm"
import type { PgColumn, PgTable } from "drizzle-orm/pg-core"
import { idArgKind, idForm, idRefusal, shortIdRange, type IdKind } from "@exp/emcp/ids"
import {
  agents,
  boards,
  issueStatuses,
  issues,
  labels,
  prompts,
  pullRequests,
  repositories,
  sessions,
  skills,
} from "@/db/schema"
import type { McpAccess } from "./scope"

type Row = { id: PgColumn; teamId: PgColumn }
const TABLES: Record<IdKind, PgTable & Row> = {
  session: sessions,
  agent: agents,
  repository: repositories,
  board: boards,
  pullRequest: pullRequests,
  label: labels,
  status: issueStatuses,
  prompt: prompts,
  skill: skills,
  issue: issues,
}

/** The UUIDs (at most 2: one is the answer, two = ambiguous) of `kind` rows
 *  in `teamIds` whose friendly id is `value`. */
async function matches(kind: IdKind, value: string, teamIds: string[]): Promise<string[]> {
  const form = idForm(kind, value)
  if (!form || teamIds.length === 0) return []
  const table = TABLES[kind]
  const inTeams = inArray(table.teamId, teamIds)
  let where
  if (form === `short`) {
    const [lo, hi] = shortIdRange(value)
    where = and(inTeams, gte(table.id, lo), lte(table.id, hi))
  } else if (form === `repoName`) {
    where = and(inTeams, sql`lower(${repositories.fullName}) = ${value.toLowerCase()}`)
  } else if (form === `boardPrefix`) {
    // #EXP-2767: a board answers to its previous prefixes too.
    where = and(inTeams, sql`(${boards.prefix} = ${value.toUpperCase()} OR ${value.toUpperCase()} = ANY(${boards.previousPrefixes}))`)
  } else {
    return []
  }
  const { db } = await import(`@/db/connection`)
  const rows = await db.select({ id: table.id }).from(table).where(where).limit(2)
  return rows.map((row) => String(row.id))
}

export interface IdResolver {
  /** The UUID `value` names as `kind`, or `value` when it takes no friendly
   *  form; throws the fixture's refusal on none or several. */
  one(kind: IdKind, arg: string, value: string): Promise<string>
}

export function idResolver(userId: string, access: McpAccess): IdResolver {
  let teams: Promise<string[]> | null = null
  // Lazy: the noun router imports this file, and its tests run without a DB.
  // #EXP-1153: a credential's grant (an OAuth client's consent, a scoped key)
  // bounds the lookup, so a friendly id never tells such a connection what the
  // member's other teams hold. A session's clamp does not: it still reaches
  // the member's own Assistant conversation outside its teams (#EXP-2107).
  const granted = !access.full && [`oauth`, `apiKey`].includes(access.origin ?? `oauth`)
  const teamIds = () =>
    (teams ??= import(`@/lib/team-membership`)
      .then((m) => m.getUserTeamIds(userId))
      .then((ids) => (granted ? ids.filter((id) => access.visibleTeamIds.has(id)) : ids)))
  return {
    async one(kind, arg, value) {
      const form = idForm(kind, value)
      if (!form) return value
      // An issue identifier goes through the one shared resolver (its own
      // grant intersection and newest-wins rule).
      if (form === `issueRef`) return (await import(`./tool-groups/shared`)).resolveIssueId(value, userId, access)
      const found = await matches(kind, value, await teamIds())
      if (found.length !== 1) throw new Error(idRefusal(kind, arg, value, found.length))
      return found[0]!
    },
  }
}

/** `args` with every top-level id argument of `tool` (`op`; null for a verb)
 *  resolved: a string, or each string of an array. Anything else is left as
 *  given. Throws the refusal of the first value naming no row or several. */
export async function resolveIdArgs(
  resolver: IdResolver,
  tool: string,
  op: string | null,
  args: Record<string, unknown>
): Promise<Record<string, unknown>> {
  let out = args
  for (const [arg, value] of Object.entries(args)) {
    const kind = idArgKind(tool, op, arg)
    if (!kind) continue
    let next: unknown = value
    if (typeof value === `string`) {
      next = await resolver.one(kind, arg, value)
    } else if (Array.isArray(value) && value.some((item) => typeof item === `string` && idForm(kind, item))) {
      next = await Promise.all(value.map((item) => (typeof item === `string` ? resolver.one(kind, arg, item) : item)))
    }
    if (next !== value) out = { ...out, [arg]: next }
  }
  return out
}
