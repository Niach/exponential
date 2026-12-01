// #EXP-2278 (fixtures/issue-ref-menu.json, whose `$comment` is the spec): THE
// `#` issue reference menu over EVERY member team. The caller ranks the
// whole pool with THE issue-search engine (no limit); this orders the ranked
// rows (exact identifier hits, then the home team, then the other teams),
// drops teams the viewer is not in, cuts at `limit` and badges every row
// that is not the home team's with its team's name. Mirrors: iOS ExpCore
// `IssueRefMenu.swift`, Android `domain/IssueRefMenu.kt`, desktop
// `domain::issue_ref_menu`.

export interface IssueRefMenuRow {
  id: string
  identifier: string
  teamId: string
}

export interface IssueRefMenuTeam {
  id: string
  name: string
}

export interface IssueRefMenuEntry<T extends IssueRefMenuRow> {
  row: T
  /** The row's team name when it is not the home team's; null otherwise. */
  badge: string | null
}

/** The query's tokens as the engine normalizes them (issue-search.json):
 *  trimmed, one leading `#` dropped, lowercased, whitespace-split, each
 *  token shorn of one leading `#`, empties dropped. */
export function issueRefMenuTokens(query: string): string[] {
  let q = query.trim()
  if (q.startsWith(`#`)) q = q.slice(1).trim()
  return q
    .toLowerCase()
    .split(/\s+/)
    .map((token) => (token.startsWith(`#`) ? token.slice(1) : token))
    .filter((token) => token.length > 0)
}

export function arrangeIssueRefMenu<T extends IssueRefMenuRow>(
  ranked: readonly T[],
  opts: {
    query: string
    /** The home team; null = none (every row badged). */
    teamId: string | null | undefined
    /** The viewer's teams (a row of any other team is dropped). */
    teams: readonly IssueRefMenuTeam[]
    limit: number
  }
): IssueRefMenuEntry<T>[] {
  const names = new Map(opts.teams.map((team) => [team.id, team.name]))
  const tokens = new Set(issueRefMenuTokens(opts.query))
  const home = opts.teamId ?? null
  const exact: T[] = []
  const own: T[] = []
  const others: T[] = []
  for (const row of ranked) {
    if (!names.has(row.teamId)) continue
    if (tokens.has(row.identifier.toLowerCase())) exact.push(row)
    else if (home !== null && row.teamId === home) own.push(row)
    else others.push(row)
  }
  return [...exact, ...own, ...others].slice(0, Math.max(0, opts.limit)).map((row) => ({
    row,
    badge: home !== null && row.teamId === home ? null : (names.get(row.teamId) ?? null),
  }))
}
