/**
 * What the server does to the foreign keys at boot (db/foreign-keys.ts), for a
 * database no server has booted on: CI's. After the drift check, which
 * re-creates the keys whose names Postgres truncated.
 *
 * Usage (from apps/web, DATABASE_URL = the target database):
 *   bun run migrate:keys
 */
import { db, pool } from "@/db/connection"
import { makeKeysDeferrable } from "@/db/foreign-keys"

console.log(`[foreign-keys] ${await makeKeysDeferrable(db)} made deferrable`)
await pool.end()
