import { and, desc, eq, gte, ilike, inArray, isNotNull, lt, or, sql, type SQL } from "drizzle-orm"
import { db } from "@/db/connection"
import { pullRequests, sessionIssues, sessions } from "@/db/schema"
import { getMemberTeamIds } from "@/lib/auth/membership"
import { escapeLikePattern } from "@/lib/like-pattern"
import { issueSearchMatchIds, scopeSql } from "@/lib/issue-search-sql"
import { treeTeams } from "@/lib/sessions/tree-teams"
import { HISTORY, historyDate, historyServerHit, historyTerms, type HistoryArgs, type HistoryServerHit, type HistoryServerRow } from "./history"

// #EXP-2341 (sessions-history.json, step 3 of THE ROUND TRIP): the server's
// half of `history` reads only clear rows it already holds. The SCOPE is the
// one rule of the session tree: visible to the member (`shared` or its
// starter), in a team of the calling tree's reach (`treeReachOfRoot`: a team
// agent = its team; the Assistant = its personal team + scopeTeamIds ∩ the
// teams the member belongs to now; a plain chat = its team + its pick), ∩ the
// credential's teams. No calling session = the member's teams.

export interface HistoryCaller {
  userId: string
  /** The calling session's root, when a session calls. */
  rootId: string | null
  /** The credential's teams (null = full access). */
  grantedTeamIds: ReadonlySet<string> | null
}

/** The teams this call may read. */
export async function historyTeams(caller: HistoryCaller): Promise<string[]> {
  const member = await getMemberTeamIds(caller.userId)
  const reach = caller.rootId ? await treeTeams(caller.rootId) : member
  const mine = new Set(member)
  return reach.filter((id) => mine.has(id) && (!caller.grantedTeamIds || caller.grantedTeamIds.has(id)))
}

/** Of the device's `reach`, the sessions the caller may see that pass the
 *  filters only the server knows (`rootId`, `issue`), in the device's order. */
export async function keptSessions(
  caller: HistoryCaller,
  teams: string[],
  args: HistoryArgs,
  issueId: string | null
): Promise<string[]> {
  const ids = [...new Set(args.reach ?? [])]
  if (ids.length === 0 || teams.length === 0) return []
  const where: (SQL | undefined)[] = [
    inArray(sessions.id, ids),
    inArray(sessions.teamId, teams),
    or(eq(sessions.shared, true), eq(sessions.userId, caller.userId)),
  ]
  if (args.sessionId) where.push(eq(sessions.id, args.sessionId))
  if (args.rootId) where.push(eq(sessions.rootId, args.rootId))
  if (issueId) {
    where.push(
      sql`exists (select 1 from ${sessionIssues} si where si.issue_id = ${issueId}::uuid and si.session_id in (${sessions.id}, ${sessions.rootId}))`
    )
  }
  const rows = await db.select({ id: sessions.id }).from(sessions).where(and(...where))
  const kept = new Set(rows.map((row) => row.id))
  return ids.filter((id) => kept.has(id))
}

const iso = (value: Date | string | null | undefined): string =>
  value instanceof Date ? value.toISOString() : value ? new Date(value).toISOString() : new Date(0).toISOString()

/** The server's own hits for a plain search: issues (title, description and
 *  their comments' words), comments, pull request titles and the titles of
 *  sessions the caller may see; newest first, at most `serverHits`. */
export async function serverHistoryHits(
  caller: HistoryCaller,
  teams: string[],
  args: HistoryArgs
): Promise<HistoryServerHit[]> {
  const query = args.query?.trim() ?? ``
  if (!query || teams.length === 0) return []
  const after = args.after ? historyDate(args.after) : null
  const before = args.before ? historyDate(args.before) : null
  const limit = HISTORY.serverHits
  const range = (column: SQL): SQL => {
    const parts: SQL[] = []
    if (after !== null) parts.push(sql`${column} >= ${new Date(after).toISOString()}::timestamptz`)
    if (before !== null) parts.push(sql`${column} < ${new Date(before).toISOString()}::timestamptz`)
    return parts.length ? sql.join(parts, sql` and `) : sql`true`
  }
  const scope = { teamIds: teams }
  // Every word (a quoted span one), any order: the device's rule.
  const words = historyTerms(query).map((term) => `%${escapeLikePattern(term)}%`)
  const allWords = (column: Parameters<typeof ilike>[0]) => and(...words.map((like) => ilike(column, like)))

  const [issueRows, commentRows, prRows, sessionRows] = await Promise.all([
    db.execute(sql`
      select i.identifier, i.title, coalesce(i.description, '') as description, i.updated_at as at
      from issues i
      where i.id in (${issueSearchMatchIds(query, scope, { limit: 200 })})
        and ${scopeSql(`i`, scope)} and ${range(sql`i.updated_at`)}
      order by i.updated_at desc
      limit ${limit}`),
    db.execute(sql`
      select i.identifier, c.body, c.created_at as at
      from comments c join issues i on i.id = c.issue_id
      where ${scopeSql(`c`, scope)} and i.deleted_at is null
        and to_tsvector('english', c.body) @@ websearch_to_tsquery('english', ${query})
        and ${range(sql`c.created_at`)}
      order by c.created_at desc
      limit ${limit}`),
    db
      .select({ number: pullRequests.number, url: pullRequests.url, title: pullRequests.title, at: pullRequests.updatedAt })
      .from(pullRequests)
      .where(
        and(
          inArray(pullRequests.teamId, teams),
          isNotNull(pullRequests.title),
          allWords(pullRequests.title),
          after !== null ? gte(pullRequests.updatedAt, new Date(after)) : undefined,
          before !== null ? lt(pullRequests.updatedAt, new Date(before)) : undefined
        )
      )
      .orderBy(desc(pullRequests.updatedAt))
      .limit(limit),
    db
      .select({ id: sessions.id, title: sessions.title, at: sessions.updatedAt })
      .from(sessions)
      .where(
        and(
          inArray(sessions.teamId, teams),
          or(eq(sessions.shared, true), eq(sessions.userId, caller.userId)),
          isNotNull(sessions.title),
          allWords(sessions.title),
          after !== null ? gte(sessions.updatedAt, new Date(after)) : undefined,
          before !== null ? lt(sessions.updatedAt, new Date(before)) : undefined
        )
      )
      .orderBy(desc(sessions.updatedAt))
      .limit(limit),
  ])

  const rows: HistoryServerRow[] = [
    ...(issueRows.rows as { identifier: string; title: string; description: string; at: Date | string }[]).map(
      (row): HistoryServerRow => ({
        source: `issue`,
        identifier: row.identifier,
        title: row.description ? `${row.title}\n${row.description}` : row.title,
        at: iso(row.at),
      })
    ),
    ...(commentRows.rows as { identifier: string; body: string; at: Date | string }[]).map(
      (row): HistoryServerRow => ({ source: `comment`, identifier: row.identifier, body: row.body, at: iso(row.at) })
    ),
    ...prRows.map((row): HistoryServerRow => ({ source: `pr`, number: row.number, url: row.url, title: row.title ?? ``, at: iso(row.at) })),
    ...sessionRows.map((row): HistoryServerRow => ({ source: `session`, id: row.id, title: row.title ?? ``, at: iso(row.at) })),
  ]
  return rows
    .map((row) => historyServerHit(row, query))
    .sort((a, b) => (a.at < b.at ? 1 : a.at > b.at ? -1 : 0))
    .slice(0, limit)
}
