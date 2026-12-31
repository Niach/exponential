// Old unsent messages: a `composer_drafts` row nobody has edited for
// COMPOSER_DRAFT_RETENTION_DAYS is deleted (composer-draft.json RETENTION).
// `updated_at` is the last edit: every upsert stamps it, nothing else writes
// the row. Saved New issue drafts (`issue_drafts`) are not touched.
//
// A device keeps a local copy only until its write has landed, so a synced
// draft that went here does not come back; a text the server never took is
// sent late and starts its own time. A field edited since it opened is never
// emptied by a row going away. The New composer's files are named by its row
// (`state.attachmentIds`): once the row is gone, session-attachment-sweep.ts
// reclaims them on its next pass.
//
// Mirrors device-code-sweep.ts's in-process scheduler shell; started once
// from server-bun.ts. Multi-instance safe: the delete is idempotent.

import { and, inArray, lte } from "drizzle-orm"
import { db } from "@/db/connection"
import { composerDrafts } from "@/db/schema"
import { reportSchedulerRun } from "@/lib/metrics/registry"

type Queryable = Pick<typeof db, `select` | `delete`>

/** Days without an edit before a draft goes. */
export const COMPOSER_DRAFT_RETENTION_DAYS = 90

const DAY_MS = 24 * 60 * 60 * 1000
export const INITIAL_DELAY_MS = 5 * 60 * 1000
const SWEEP_INTERVAL_MS = 60 * 60 * 1000
const BATCH = 500

/** One pass; the clock and the connection are injectable. */
export async function runComposerDraftSweep(
  now: Date = new Date(),
  on: Queryable = db
): Promise<{ draftsDeleted: number }> {
  const due = lte(composerDrafts.updatedAt, new Date(now.getTime() - COMPOSER_DRAFT_RETENTION_DAYS * DAY_MS))
  let draftsDeleted = 0
  for (;;) {
    const deleted = await on
      .delete(composerDrafts)
      // `due` again on the row itself: an edit that lands meanwhile keeps it.
      .where(and(inArray(composerDrafts.id, on.select({ id: composerDrafts.id }).from(composerDrafts).where(due).limit(BATCH)), due))
      .returning({ id: composerDrafts.id })
    draftsDeleted += deleted.length
    if (deleted.length < BATCH) return { draftsDeleted }
  }
}

let started = false
let running = false

async function sweep(): Promise<void> {
  if (running) return
  running = true
  const startMs = performance.now()
  try {
    const { draftsDeleted } = await runComposerDraftSweep()
    reportSchedulerRun(`composer-draft-sweep`, {
      ok: true,
      durationMs: performance.now() - startMs,
      detail: `${draftsDeleted} deleted`,
    })
    if (draftsDeleted > 0) console.log(`[composer-draft-sweep] deleted ${draftsDeleted} old draft(s)`)
  } catch (err) {
    reportSchedulerRun(`composer-draft-sweep`, {
      ok: false,
      durationMs: performance.now() - startMs,
      error: String(err),
    })
    console.error(`[composer-draft-sweep] sweep failed:`, err)
  } finally {
    running = false
  }
}

/** Start the in-process scheduler, once at boot (server-bun.ts). */
export function startComposerDraftSweepScheduler(): void {
  if (started) return
  started = true
  setTimeout(() => {
    void sweep()
  }, INITIAL_DELAY_MS)
  setInterval(() => {
    void sweep()
  }, SWEEP_INTERVAL_MS)
}
