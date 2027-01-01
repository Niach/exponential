// Old records of sent mails: an `email_deliveries` row goes
// EMAIL_DELIVERY_RETENTION_DAYS after it was written, whatever became of the
// mail. What reads the table looks back a week at most (the invitation limit,
// the digest's pace) or is the admin console. The addresses we no longer
// write to (`email_bounces`) are another table and stay.
//
// A comment mailed to a reporter names its record (`comments.email_delivery_id`,
// server-only, no client reads it) and loses the reference with it. That is
// no edit, so the timestamps of the comment and its issue are kept.
//
// Mirrors composer-draft-sweep.ts's in-process scheduler shell; started once
// from server-bun.ts. Multi-instance safe: the delete is idempotent.

import { inArray, lte, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { emailDeliveries } from "@/db/schema"
import { reportSchedulerRun } from "@/lib/metrics/registry"

type Transactional = Pick<typeof db, `transaction`>

export const EMAIL_DELIVERY_RETENTION_DAYS = 90

const DAY_MS = 24 * 60 * 60 * 1000
export const INITIAL_DELAY_MS = 5 * 60 * 1000
const SWEEP_INTERVAL_MS = 60 * 60 * 1000
const BATCH = 500

/** One pass; the clock and the connection are injectable. */
export async function runEmailDeliverySweep(
  now: Date = new Date(),
  on: Transactional = db
): Promise<{ recordsDeleted: number }> {
  const due = lte(emailDeliveries.createdAt, new Date(now.getTime() - EMAIL_DELIVERY_RETENTION_DAYS * DAY_MS))
  let recordsDeleted = 0
  for (;;) {
    const deleted = await on.transaction(async (tx) => {
      await tx.execute(sql`SELECT set_config('exponential.preserve_timestamps', 'on', true)`)
      return tx
        .delete(emailDeliveries)
        .where(inArray(emailDeliveries.id, tx.select({ id: emailDeliveries.id }).from(emailDeliveries).where(due).limit(BATCH)))
        .returning({ id: emailDeliveries.id })
    })
    recordsDeleted += deleted.length
    if (deleted.length < BATCH) return { recordsDeleted }
  }
}

let started = false
let running = false

async function sweep(): Promise<void> {
  if (running) return
  running = true
  const startMs = performance.now()
  try {
    const { recordsDeleted } = await runEmailDeliverySweep()
    reportSchedulerRun(`email-delivery-sweep`, {
      ok: true,
      durationMs: performance.now() - startMs,
      detail: `${recordsDeleted} deleted`,
    })
    // Every run, also with 0: the line shows that it ran.
    console.log(`[email-delivery-sweep] deleted ${recordsDeleted} mail record(s) older than ${EMAIL_DELIVERY_RETENTION_DAYS} days`)
  } catch (err) {
    reportSchedulerRun(`email-delivery-sweep`, {
      ok: false,
      durationMs: performance.now() - startMs,
      error: String(err),
    })
    console.error(`[email-delivery-sweep] sweep failed:`, err)
  } finally {
    running = false
  }
}

/** Start the in-process scheduler, once at boot (server-bun.ts). */
export function startEmailDeliverySweepScheduler(): void {
  if (started) return
  started = true
  setTimeout(() => {
    void sweep()
  }, INITIAL_DELAY_MS)
  setInterval(() => {
    void sweep()
  }, SWEEP_INTERVAL_MS)
}
