// #EXP-2335 (fixtures/tree.json END): an End never ends a WORKING session
// below the one it names. Shared by the TS reference, the server
// (apps/web lib/sessions/lifecycle.ts) and, ported, eagent-hub-core.

export interface SpareRow {
  id: string
  parentId: string | null
  busy: boolean
  /** #EXP-1731: a subagent row runs in its parent's process. */
  subagentKey?: string | null
}

/**
 * The rows of `topId`'s live subtree an End of `topId` SPARES: every
 * descendant mid-turn (`busy`), every ancestor of one up to (not including)
 * `topId` (its report needs a live parent chain), and the subagent rows of
 * a spared session (they run in its process). A subagent's own `busy` never
 * spares anything. `topId` itself always ends.
 */
export function sparedOnEnd(rows: readonly SpareRow[], topId: string): Set<string> {
  const byId = new Map(rows.map((row) => [row.id, row]))
  const spared = new Set<string>()
  for (const row of rows) {
    if (row.id === topId || !row.busy || row.subagentKey) continue
    let at: SpareRow | undefined = row
    while (at && at.id !== topId && !spared.has(at.id)) {
      spared.add(at.id)
      at = at.parentId ? byId.get(at.parentId) : undefined
    }
  }
  for (const row of rows) {
    if (row.subagentKey && row.parentId && spared.has(row.parentId)) spared.add(row.id)
  }
  return spared
}
