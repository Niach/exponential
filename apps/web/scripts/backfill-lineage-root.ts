/**
 * #EXP-2804: the one-time backfill of `sessions.lineage_root_id` for rows
 * inserted before migration 0355 (the server writes it at insert since).
 * NOT part of any deploy: run it once after the migration, any time; a NULL
 * meanwhile reads as `root_id` on every client.
 *
 * Every row is read once (id, root, starter, lineage: ~10^5 rows is a few
 * MB), the lineages are resolved in memory (`resolveLineages`: a root
 * follows `started_by_session_id` up, a child takes its root's), and only
 * rows still NULL are written, in batches of BATCH ids, each its own short
 * transaction: no long-held row locks on `sessions`, and a row the server
 * stamped meanwhile is never overwritten. Re-running is safe.
 *
 * Only rows started after FEED-386 (#423) carry a starter; older
 * session-started roots resolve to their own id (what the column's NULL
 * fallback already said).
 *
 * Without `--apply` nothing is written and only the counts print.
 *
 * Usage (from apps/web, DATABASE_URL = the target database):
 *   bun scripts/backfill-lineage-root.ts            # dry run
 *   bun scripts/backfill-lineage-root.ts --apply
 */
import { sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { sessions } from "@/db/schema"
import { resolveLineages } from "@/lib/sessions/lineage"

const apply = process.argv.includes(`--apply`)
const BATCH = 500

const rows = await db
  .select({
    id: sessions.id,
    rootId: sessions.rootId,
    startedBySessionId: sessions.startedBySessionId,
    lineageRootId: sessions.lineageRootId,
  })
  .from(sessions)
const lineages = resolveLineages(rows)
const pending = rows
  .filter((row) => row.lineageRootId === null)
  .map((row) => ({ id: row.id, rootId: row.rootId, lineage: lineages.get(row.id)! }))
const outsideRoot = pending.filter((row) => row.lineage !== row.rootId).length

console.log(`[lineage-root] sessions: ${rows.length}`)
console.log(`[lineage-root] without a lineage: ${pending.length} (${outsideRoot} in a lineage beyond their own root)`)

if (!apply) {
  console.log(`[lineage-root] dry run: nothing written (pass --apply)`)
  process.exit(0)
}

let written = 0
for (let i = 0; i < pending.length; i += BATCH) {
  const slice = pending.slice(i, i + BATCH)
  const values = sql.join(
    slice.map((row) => sql`(${row.id}::uuid, ${row.lineage}::uuid)`),
    sql`, `
  )
  const result = await db.execute(sql`
    UPDATE sessions SET lineage_root_id = v.lineage
    FROM (VALUES ${values}) AS v(id, lineage)
    WHERE sessions.id = v.id AND sessions.lineage_root_id IS NULL
  `)
  written += (result as { rowCount?: number | null }).rowCount ?? 0
}
console.log(`[lineage-root] applied: ${written} rows written`)
process.exit(0)
