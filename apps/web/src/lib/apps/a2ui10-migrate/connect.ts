import { drizzle } from "drizzle-orm/node-postgres"
import pg from "pg"

/** The migration script's own connection (never the server's pool). `readOnly`
 *  (a dry run): Postgres refuses every write of the session. */
export function connectMigration(connectionString: string, options: { readOnly: boolean }) {
  // #EXP-2165: read-only from the connection's startup packet, never a SET
  // queued beside the first query on the same client (pg 9 refuses that).
  const pool = new pg.Pool({ connectionString, max: 1, ...(options.readOnly ? { options: `-c default_transaction_read_only=on` } : {}) })
  return { db: drizzle({ client: pool, casing: `snake_case` }), close: () => pool.end() }
}
