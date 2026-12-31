// Real-Postgres tests (EXP-1284 review T16). Most suites mock the db; the
// ones that lock DATABASE rules (triggers, row locks, migrations' backfills,
// the chat helpers' SQL) run against the migrated dev/CI Postgres named by
// DATABASE_URL instead, each case inside ONE transaction that is always
// rolled back, so they leave nothing behind and can run beside a dev server.
//
// They SKIP (never fail) when that database is not reachable or not ready:
// CI's unit job sets an unreachable dummy URL (db/connection.ts throws at
// import without one), and a fresh checkout may not have applied the custom
// triggers yet. `realDbReady` names what is missing so a skip is never silent
// about why. #NEW-90: with REAL_DB_REQUIRED set (the release suite) a database
// that is not ready FAILS the suite instead, so a green run means they ran.
import pg, { Pool } from "pg"
import { afterAll, beforeAll } from "vitest"
import { sql, type SQL } from "drizzle-orm"
import { db } from "@/db/connection"

// eslint-disable-next-line quotes -- esbuild rejects template literals inside typeof import()
export type RealDbTx = Parameters<Parameters<typeof import("@/db/connection").db.transaction>[0]>[0]

/** Probes DATABASE_URL once, with a short timeout. `requires` = SQL that must
 *  answer one row with a true `ok` (the schema/trigger state a suite needs). */
export async function probeRealDb(requires: string): Promise<{ ok: boolean; reason: string }> {
  guardOneQueryPerClient()
  const probe = await probeOnce(requires)
  if (!probe.ok && process.env.REAL_DB_REQUIRED) throw new Error(`real-DB suite required but not ready: ${probe.reason}`)
  return probe
}

async function probeOnce(requires: string): Promise<{ ok: boolean; reason: string }> {
  const url = process.env.DATABASE_URL
  if (!url) return { ok: false, reason: `DATABASE_URL is not set` }
  const pool = new Pool({ connectionString: url, connectionTimeoutMillis: 1500, max: 1 })
  try {
    const { rows } = await pool.query<{ ok: boolean }>(requires)
    return rows[0]?.ok
      ? { ok: true, reason: `` }
      : { ok: false, reason: `the database is not migrated or its custom triggers are not applied` }
  } catch (e) {
    return { ok: false, reason: e instanceof Error ? e.message : String(e) }
  } finally {
    await pool.end().catch(() => {})
  }
}

/** #EXP-2165: a query sent to a pg client that is still executing one (a
 *  `Promise.all` over one transaction, a SET queued beside the first query)
 *  is a deprecation warning in pg 8 and an error in pg 9. Every real-DB file
 *  records them and fails at its end, naming the query and the code that sent
 *  it; `allOn` (db/all-on.ts) runs a transaction's queries in order. */
const overlaps: string[] = []
let guarded = false
function guardOneQueryPerClient(): void {
  if (!guarded) {
    guarded = true
    const proto = pg.Client.prototype as unknown as { query: (...args: unknown[]) => unknown; _activeQuery?: unknown; _queryQueue?: unknown[] }
    const query = proto.query
    proto.query = function (this: typeof proto, ...args: unknown[]) {
      if (this._activeQuery || (this._queryQueue?.length ?? 0) > 0) {
        const text = typeof args[0] === `string` ? args[0] : (args[0] as { text?: string } | undefined)?.text
        const limit = Error.stackTraceLimit
        Error.stackTraceLimit = 50
        const stack = new Error().stack ?? ``
        Error.stackTraceLimit = limit
        const from = stack.split(`\n`).find((line) => line.includes(`/src/`) && !line.includes(`/src/test/`))?.trim() ?? `(no app frame)`
        overlaps.push(`${String(text).replace(/\s+/g, ` `).slice(0, 120)} ← ${from}`)
      }
      return query.apply(this, args)
    }
  }
  afterAll(() => {
    const seen = overlaps.splice(0)
    if (seen.length > 0) throw new Error(`a pg client got a query while executing another (pg 9 refuses it; use allOn):\n${[...new Set(seen)].join(`\n`)}`)
  })
}

class Rollback extends Error {}

/** Runs `fn` in a transaction and ROLLS IT BACK, whatever happens. */
export async function inRollback(fn: (tx: RealDbTx) => Promise<void>): Promise<void> {
  const rollback = new Rollback(`rollback`)
  try {
    await db.transaction(async (tx) => {
      await fn(tx)
      throw rollback
    })
  } catch (e) {
    if (e !== rollback) throw e
  }
}

/** Runs `fn` again when Postgres rolled it back for a concurrent writer: a
 *  deadlock victim (40P01) or a REPEATABLE READ serialization failure
 *  (40001), up to 5 times. The real-DB files run side by side on ONE
 *  database and some replay table-wide migrations (host-spoofing's 0206/0213
 *  lock every `device_first_seen` row and FK-check their users), so a suite
 *  can lose to a neighbour it did nothing wrong to. Only for work that is
 *  safe to repeat: a rolled-back replay, an idempotent
 *  `DELETE … WHERE id IN (own ids)`. */
export async function retryingConflict<T>(run: () => Promise<T>): Promise<T> {
  for (let attempt = 1; ; attempt++) {
    try {
      return await run()
    } catch (error) {
      const e = error as { code?: string; cause?: { code?: string } }
      const code = e.code ?? e.cause?.code
      if ((code !== `40P01` && code !== `40001`) || attempt >= 5) throw error
    }
  }
}

/** Shadows each of `tables`, for the rest of `tx`, with a TEMP copy of only
 *  the rows `where` selects. Postgres resolves an unqualified name in
 *  `pg_temp` first, so a table-wide migration replayed verbatim afterwards
 *  reads and rewrites the case's own rows only: it never row-locks what the
 *  real-DB files beside it commit (the rollback drops the copies). */
export async function shadowTables(tx: RealDbTx, tables: readonly string[], where: SQL): Promise<void> {
  for (const table of tables) {
    const name = sql.identifier(table)
    await tx.execute(sql`CREATE TEMP TABLE ${name} (LIKE public.${name} INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING INDEXES) ON COMMIT DROP`)
    await tx.execute(sql`INSERT INTO pg_temp.${name} SELECT * FROM public.${name} WHERE ${where}`)
  }
}

/** #NEW-135: holds `name` until the transaction ends, so the cases of
 *  DIFFERENT files that write the same index wait for one another instead of
 *  deadlocking (two long transactions inserting into one HNSW index do). */
export async function oneAtATime(tx: RealDbTx, name: string): Promise<void> {
  await tx.execute(sql`select pg_advisory_xact_lock(hashtext(${name}))`)
}

/** #EXP-3021: the files that call this with the same `name` run one after the
 *  other, from their first case until their own `afterAll`s are done. For
 *  suites whose committed rows ARE the neighbour's input (the cloud
 *  scheduler places devices on any connected host of the database). Call it
 *  before the file's other hooks: `afterAll`s run last to first. */
export function filesOneAtATime(name: string): void {
  const client = new pg.Client({ connectionString: process.env.DATABASE_URL })
  beforeAll(async () => {
    await client.connect()
    await client.query(`select pg_advisory_lock(hashtext($1))`, [name])
  }, 180_000)
  // The lock goes with its connection, also when the worker dies.
  afterAll(() => client.end())
}

/** #VAPP-351: waits until the event log's visibility horizon (events-feed.ts
 *  `eventHorizon`, `pg_snapshot_xmin`) has passed every one of `txIds`, so a
 *  feed read from then on MUST return those rows. The real-DB files run side
 *  by side on ONE database and most hold a case-long transaction
 *  (`inRollback`): one opened before a row's commit keeps the row behind the
 *  horizon until it ends. Wait for exactly that, never a fixed delay. */
export async function eventsVisible(txIds: readonly (string | bigint | number)[], timeoutMs = 45_000): Promise<void> {
  const top = txIds.reduce<bigint>((max, id) => (BigInt(id) > max ? BigInt(id) : max), 0n)
  const deadline = Date.now() + timeoutMs
  for (;;) {
    const result = await db.execute(sql`SELECT pg_snapshot_xmin(pg_current_snapshot())::text AS xmin`)
    const xmin = BigInt((result.rows[0] as { xmin: string }).xmin)
    if (xmin > top) return
    if (Date.now() > deadline) throw new Error(`event horizon ${xmin} still at or below tx ${top} after ${timeoutMs} ms: a transaction older than the rows never ended`)
    await new Promise((resolve) => setTimeout(resolve, 25))
  }
}
