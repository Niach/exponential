// Foreign keys that a transaction may check at its end.
//
// Deleting a person, a team or a chat follows many keys in one statement, in
// several steps, and a row can be written more than once on the way. Checked
// after each write, its other keys can still name a row that is already gone
// and whose own step is next. `keysCheckedAtEnd` has Postgres check them once,
// when every step has run; what then still names a missing row is an error,
// as ever. That takes keys declared DEFERRABLE, which neither drizzle's schema
// nor its migrations can say: `makeKeysDeferrable` does it at boot (CI:
// scripts/make-keys-deferrable.ts). INITIALLY IMMEDIATE, so nothing changes
// for anybody who does not ask.
import { sql } from "drizzle-orm"
import type { NodePgDatabase } from "drizzle-orm/node-postgres"

type Db = Pick<NodePgDatabase, `execute` | `transaction`>

/** An ALTER waits this long for its table, so it holds nobody up longer. */
const LOCK_TIMEOUT = `500ms`
const ROUNDS = 5
const PAUSE_MS = 3_000

async function checkedAtOnce(db: Pick<Db, `execute`>) {
  const { rows } = await db.execute<{ table: string; key: string }>(sql`
    SELECT conrelid::regclass::text AS "table", quote_ident(conname) AS "key"
    FROM pg_constraint
    WHERE contype = 'f' AND NOT condeferrable AND conparentid = 0 AND connamespace = 'public'::regnamespace
    ORDER BY 1, 2`)
  return rows
}

/** Idempotent; one short transaction per key (only the catalog is written).
 *  A table that stays locked (a backup reads them all) is asked once a round.
 *  Returns how many it changed; throws when a busy table kept its key. */
export async function makeKeysDeferrable(db: Db, pauseMs = PAUSE_MS): Promise<number> {
  let changed = 0
  let error: unknown
  for (let round = 0; round < ROUNDS; round++) {
    const keys = await checkedAtOnce(db)
    if (keys.length === 0) return changed
    if (round > 0) await new Promise((resolve) => setTimeout(resolve, pauseMs))
    const busy = new Set<string>()
    for (const { table, key } of keys) {
      if (busy.has(table)) continue
      try {
        await db.transaction(async (tx) => {
          await tx.execute(sql`SELECT set_config('lock_timeout', ${LOCK_TIMEOUT}, true)`)
          await tx.execute(sql.raw(`ALTER TABLE ${table} ALTER CONSTRAINT ${key} DEFERRABLE INITIALLY IMMEDIATE`))
        })
        changed += 1
      } catch (e) {
        error = e
        busy.add(table)
      }
    }
  }
  const left = await checkedAtOnce(db)
  if (left.length > 0) throw new Error(`${left.length} foreign keys are not deferrable yet`, { cause: error })
  return changed
}

/** Runs the deletes in `run` and checks the foreign keys once, right after
 *  it. For deletes that other rows follow; `tx` must be a transaction. */
export async function keysCheckedAtEnd<T>(tx: Pick<Db, `execute`>, run: () => Promise<T>): Promise<T> {
  await tx.execute(sql`SET CONSTRAINTS ALL DEFERRED`)
  const result = await run()
  await tx.execute(sql`SET CONSTRAINTS ALL IMMEDIATE`)
  return result
}
