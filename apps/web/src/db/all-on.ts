type Thunks = readonly (() => PromiseLike<unknown> | unknown)[]
type Results<T extends Thunks> = { -readonly [K in keyof T]: Awaited<ReturnType<T[K]>> }

/**
 * #EXP-2165: runs `queries` on `executor`: side by side on the pool (each
 * takes its own connection), one after the other on anything else. A
 * transaction is ONE connection, and `Promise.all` over it queued queries on
 * a client already executing one: pg 8 warns ("client.query() when the
 * client is already executing a query"), pg 9 throws. Each query is a thunk,
 * so nothing starts before its turn. A transaction is told by its
 * `rollback` (drizzle's PgTransaction; the database object has none).
 */
export async function allOn<const T extends Thunks>(executor: unknown, queries: T): Promise<Results<T>> {
  if (!isTransaction(executor)) return (await Promise.all(queries.map((query) => query()))) as Results<T>
  const results: unknown[] = []
  for (const query of queries) results.push(await query())
  return results as Results<T>
}

function isTransaction(executor: unknown): boolean {
  return typeof (executor as { rollback?: unknown } | null)?.rollback === `function`
}
