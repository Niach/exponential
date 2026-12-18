/**
 * #EXP-2804: a session's start lineage (`sessions.lineage_root_id`): the root
 * reached by following `started_by_session_id` across new-root starts. eDE's
 * Stop on computer use takes the screen back from a whole lineage, so an
 * agent of a stopped tree cannot escape into a root it starts itself.
 *
 * Written by the server at insert, ONLY from rows it holds (the calling
 * session's own row, the parent row), never from any input. NULL = an older
 * row: it reads as its `root_id`.
 */

/** The lineage a row stands for: its own, else its root (an older row). */
export function lineageOf(row: { rootId: string; lineageRootId: string | null }): string {
  return row.lineageRootId ?? row.rootId
}

/** A new root's lineage: the calling session's, else (a person's start)
 *  the root's own id. */
export function newRootLineage(id: string, caller: { rootId: string; lineageRootId: string | null } | null): string {
  return caller ? lineageOf(caller) : id
}

/** A child's lineage: its parent's (= its root's). */
export function childLineage(parent: { rootId: string; lineageRootId: string | null }): string {
  return lineageOf(parent)
}

/** One row as the backfill reads it. */
export interface LineageRow {
  id: string
  rootId: string
  startedBySessionId: string | null
  lineageRootId: string | null
}

/**
 * The lineage of every row (the backfill, `scripts/backfill-lineage-root.ts`):
 * a root follows its starter's root up while one is known; a value a row
 * already carries wins (the server wrote it at insert). A starter no longer
 * there ends the walk at the root that names it. A cycle (impossible for
 * real starts, which come after their starter) resolves to its smallest root
 * id, so every root on it agrees. A child takes its root's lineage.
 */
export function resolveLineages(rows: readonly LineageRow[]): Map<string, string> {
  const byId = new Map(rows.map((row) => [row.id, row]))
  const rootLineage = new Map<string, string>()

  const ofRoot = (rootId: string): string => {
    const known = rootLineage.get(rootId)
    if (known) return known
    const chain: string[] = []
    const seen = new Map<string, number>()
    let current = rootId
    let result: string
    for (;;) {
      const cached = rootLineage.get(current)
      if (cached) {
        result = cached
        break
      }
      const row = byId.get(current)
      if (row?.lineageRootId) {
        result = row.lineageRootId
        break
      }
      if (seen.has(current)) {
        const cycle = chain.slice(seen.get(current))
        result = cycle.reduce((min, id) => (id < min ? id : min))
        break
      }
      seen.set(current, chain.length)
      chain.push(current)
      const starter = row?.startedBySessionId ? byId.get(row.startedBySessionId) : undefined
      if (!starter) {
        result = current
        break
      }
      current = starter.rootId
    }
    for (const id of chain) rootLineage.set(id, result)
    return result
  }

  const out = new Map<string, string>()
  for (const row of rows) out.set(row.id, row.lineageRootId ?? ofRoot(row.rootId))
  return out
}
