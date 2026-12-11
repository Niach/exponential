/**
 * Quotes a value as a SQL string literal for an Electric shape `where` clause.
 *
 * WARNING: only pass database-derived values (ids read back from our own
 * tables) — NEVER raw user input. Electric's where param has no server-side
 * parameter binding, so this naive escaping is the only barrier; it handles
 * quote doubling but is not a general-purpose SQL sanitizer.
 */
export function sqlStringLiteral(value: string): string {
  return `'${value.replace(/'/g, `''`)}'`
}

export function buildWhereClause(column: string, ids: string[]): string {
  if (ids.length === 0) {
    return `"${column}" = ${sqlStringLiteral(`00000000-0000-0000-0000-000000000000`)}`
  }

  // Sort so the same id SET always yields byte-identical SQL. Membership
  // queries return rows in heap order, which can flip between requests — and
  // the where clause is part of Electric's shape identity, so an order flip
  // rotates the shape handle and 409-loops every syncing client.
  const escapedIds = [...ids].sort().map(sqlStringLiteral).join(`,`)
  return `"${column}" IN (${escapedIds})`
}

/**
 * IN-clause over non-id text values (e.g. an enum column). Values MUST be
 * enum literals from the domain contract — never user input (same warning as
 * sqlStringLiteral). Sorted for stable shape identity.
 */
export function buildTextInClause(column: string, values: string[]): string {
  if (values.length === 0) {
    // Impossible-match fallback mirroring buildWhereClause.
    return `"${column}" = ${sqlStringLiteral(`__none__`)}`
  }
  const escaped = [...values].sort().map(sqlStringLiteral).join(`,`)
  return `"${column}" IN (${escaped})`
}

/**
 * Overlap clause over a trigger-maintained uuid[] mirror column (REV-37,
 * users.team_ids via sync_user_team_ids). Ids MUST be database-derived uuids
 * (same warning as sqlStringLiteral — they are interpolated into an array
 * literal, so they additionally must never contain `,`/`{`/`}`; uuids can't).
 * Sorted so the same id SET always yields byte-identical SQL (shape-identity
 * stability, see buildWhereClause). Empty input returns the impossible-match
 * sentinel — an empty-array overlap would match nothing too, but the sentinel
 * keeps the byte-stable convention of the other builders.
 */
export function buildArrayOverlapClause(column: string, ids: string[]): string {
  if (ids.length === 0) {
    return `"${column}" && '{00000000-0000-0000-0000-000000000000}'::uuid[]`
  }
  const sorted = [...ids].sort()
  return `"${column}" && '{${sorted.join(`,`)}}'::uuid[]`
}

/**
 * The shared member where clause of the board-scoped child shapes (issues,
 * comments, attachments, issue_labels, issue_subscribers, issue_events,
 * pull_request_issues): team-scoped via the denormalized `team_id`, trash-aware
 * via the trigger-maintained `board_deleted_at` mirror (REV2-5) and
 * archive-aware via `board_archived_at` (EXP-500). All three parts are stable
 * across board create/trash/restore/archive/unarchive, so the shape identity
 * only changes on actual team-membership changes (whose wholesale resync is
 * legitimate). Board-less rows (issue-less notifications) keep both mirrors
 * NULL and therefore always match. Pass an empty teamIds list for anonymous
 * callers — the impossible-match sentinel keeps the clause byte-stable and
 * matches nothing.
 */
export function buildTeamScopedChildWhere(teamIds: string[]): string {
  return andClauses(
    buildWhereClause(`team_id`, teamIds),
    `"board_deleted_at" IS NULL`,
    `"board_archived_at" IS NULL`
  )
}

/** AND-combines clauses, parenthesizing each. */
export function andClauses(...clauses: string[]): string {
  if (clauses.length === 1) return clauses[0]
  return clauses.map((clause) => `(${clause})`).join(` AND `)
}

/** OR-combines clauses, parenthesizing each. */
export function orClauses(...clauses: string[]): string {
  if (clauses.length === 1) return clauses[0]
  return clauses.map((clause) => `(${clause})`).join(` OR `)
}

/**
 * EXP-1291: the session tree's ONE visibility rule ×4 — a team member sees
 * a session (and its messages, issues) when it is `shared` (started on a
 * device shared with the team) or they started it. `ownerColumn` = `user_id`
 * on `sessions`, the `owner_id` mirror on its child tables. Static per user:
 * the identity rotates only on membership changes.
 */
export function buildSessionVisibleWhere(
  teamIds: string[],
  userId: string | null,
  ownerColumn: `user_id` | `owner_id`
): string {
  if (!userId) return buildWhereClause(`id`, [])
  return andClauses(
    buildWhereClause(`team_id`, teamIds),
    orClauses(`"shared" = true`, `"${ownerColumn}" = ${sqlStringLiteral(userId)}`)
  )
}

/** #EXP-2722: how far back the `ci-jobs` shape keeps completed jobs. */
export const CI_JOBS_WINDOW_HOURS = 24
/** The cutoff moves in steps of this many hours: each step is a new shape
 *  (one must-refetch per client), so it moves 4× a day, not every request. */
export const CI_JOBS_STEP_HOURS = 6

/**
 * #EXP-2722: the `ci-jobs` shape holds open jobs plus those completed in the
 * last 24–30 h. The whole table (98k rows on prod, 2026-12-11) ran Android's
 * heap out on every start. The cutoff is floored to a 6 h step, so it is
 * byte-identical for every request inside a step (stable shape identity). Electric
 * accepts the `::timestamptz` literal; a text compare on the `status` enum
 * is refused, so open = `completed_at IS NULL`.
 */
export function buildCiJobsRecentClause(now: Date = new Date()): string {
  const step = CI_JOBS_STEP_HOURS * 3_600_000
  const cutoff = new Date(Math.floor(now.getTime() / step) * step - CI_JOBS_WINDOW_HOURS * 3_600_000)
  return orClauses(
    `"completed_at" IS NULL`,
    `"completed_at" >= ${sqlStringLiteral(cutoff.toISOString())}::timestamptz`
  )
}
