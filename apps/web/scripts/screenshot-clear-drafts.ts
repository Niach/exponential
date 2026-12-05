/**
 * #EXP-2424: delete the capture identities' composer drafts before a launch.
 *
 * Composer drafts are SYNCED rows (`composer_drafts`, #FEED-219): a capture
 * that types into a composer (`composer-slash-menu` types `/`, `search-list`
 * types `Explain #`) leaves its text in the demo user's draft, and the next
 * launch that opens the same composer, on ANY client, restores it and types
 * its own text after it. The desktop lane photographed `//` instead of the `/`
 * menu (session-slash-menu) and `Explain #Explain #/` in search-list.
 *
 * Usage (from apps/web; the desktop lane calls it before every view):
 *   bun run screenshots:clear-drafts
 *
 * It DELETES, so it refuses a non-local DATABASE_URL (`--allow-remote`) and the
 * SHARED dev DB (`--shared-dev-db`; the default `bun run shots` path passes it).
 */
import { inArray } from "drizzle-orm"
import { db } from "@/db/connection"
import { composerDrafts, users } from "@/db/schema"
import { DEMO_EMAIL, NEWCOMER_EMAIL, STARTER_EMAIL } from "./screenshot-demo"
import { assertLocalDatabase, assertNotSharedDevDatabase } from "./lib/local-db-guard"

const CONSEQUENCE = `screenshots:clear-drafts DELETES the capture identities' composer drafts.`

const CAPTURE_IDENTITIES = [DEMO_EMAIL, NEWCOMER_EMAIL, STARTER_EMAIL]

async function main() {
  assertLocalDatabase(CONSEQUENCE)
  assertNotSharedDevDatabase(CONSEQUENCE)
  const owners = await db.select({ id: users.id }).from(users).where(inArray(users.email, CAPTURE_IDENTITIES))
  if (owners.length === 0) {
    console.log(`no ${CAPTURE_IDENTITIES.join(` / `)} — no drafts to clear`)
    process.exit(0)
  }
  const removed = await db
    .delete(composerDrafts)
    .where(
      inArray(
        composerDrafts.userId,
        owners.map((owner) => owner.id)
      )
    )
    .returning({ key: composerDrafts.key })
  console.log(removed.length === 0 ? `no composer drafts` : `cleared ${removed.length} composer draft(s): ${removed.map((row) => row.key).join(`, `)}`)
  process.exit(0)
}

main().catch((err) => {
  console.error(err instanceof Error ? err.message : err)
  process.exit(1)
})
