/**
 * #EXP-2296 (#EXP-2283 schema step 2): the ONE-SHOT backfill of stored
 * plaintext plan cards to `pages` only (lib/sessions/plan-pages-backfill.ts).
 * Approved by Danny on 2026-12-04; IRREVERSIBLE once applied (the markdown
 * `plan` + `questions` are dropped; the pages hold the same content, split
 * exactly as every client splits it today). NOT part of any deploy: run it by
 * hand AFTER the web image with #EXP-2296 is live (that server no longer
 * writes the copy, and every reader reads pages).
 *
 * Sealed cards are never touched (the server cannot open them): clients keep
 * `planPages`' split for those, permanently.
 *
 * Without `--apply` nothing is written: it walks every matching row,
 * converts it in memory and prints the counts.
 *
 * Usage (from apps/web, DATABASE_URL = the target database):
 *   bun scripts/backfill-plan-pages.ts            # dry run: counts only
 *   bun scripts/backfill-plan-pages.ts --apply    # write (batches of 500)
 *   bun scripts/backfill-plan-pages.ts --apply --batch 200
 * Re-running is safe: a converted card no longer matches; `remaining` = 0
 * when done. A row whose card changed between read and write is skipped
 * and picked up by the next run.
 */
import { db } from "@/db/connection"
import { backfillPlanPages, countLegacyPlanCards } from "@/lib/sessions/plan-pages-backfill"

const apply = process.argv.includes(`--apply`)
const batchArg = process.argv.indexOf(`--batch`)
const batch = batchArg >= 0 ? Number(process.argv[batchArg + 1]) : 500
if (!Number.isInteger(batch) || batch < 1 || batch > 5000) throw new Error(`--batch takes 1..5000`)

const before = await countLegacyPlanCards(db)
console.log(`[plan-pages] plaintext plan cards still holding plan/questions: ${before}`)
const counts = await backfillPlanPages(db, { apply, batch, log: (line) => console.log(line) })
console.log(`[plan-pages] matched ${counts.matched}: ${counts.split} legacy text cards split into pages, ${counts.copyDropped} paged cards lose the joined copy`)
if (counts.empty > 0) console.log(`[plan-pages] ${counts.empty} legacy cards had no text and no questions (stored with no pages)`)
if (apply) {
  console.log(`[plan-pages] written ${counts.written}; remaining ${await countLegacyPlanCards(db)}`)
} else {
  console.log(`[plan-pages] dry run: nothing written (pass --apply)`)
}
process.exit(0)
