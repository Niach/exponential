// Ends what a password reset could not end at once (`access_ends.due_at`,
// written before the password): every minute, until it went through. Started
// once from server-bun.ts; two servers doing it is harmless.
import { lte } from "drizzle-orm"
import { db } from "@/db/connection"
import { accessEnds } from "@/db/schema"
import { endAccess } from "@/lib/auth/end-access"
import { reportSchedulerRun } from "@/lib/metrics/registry"

const EVERY_MS = 60_000

export async function runEndAccessRetry(now: Date = new Date()): Promise<{ ended: number; failed: number }> {
  const due = await db
    .select({ userId: accessEnds.userId, keep: accessEnds.keepSignInId })
    .from(accessEnds)
    // Younger ones are still being ended by their own request.
    .where(lte(accessEnds.dueAt, new Date(now.getTime() - EVERY_MS)))
    .limit(100)
  let failed = 0
  for (const row of due) {
    try {
      await endAccess(db, row.userId, row.keep)
    } catch (err) {
      failed++
      console.error(`[end-access] retry failed:`, err)
    }
  }
  return { ended: due.length - failed, failed }
}

let running = false
async function tick(): Promise<void> {
  if (running) return
  running = true
  const startMs = performance.now()
  try {
    const { ended, failed } = await runEndAccessRetry()
    reportSchedulerRun(`end-access`, { ok: failed === 0, durationMs: performance.now() - startMs, detail: `${ended} ended, ${failed} failed` })
  } catch (err) {
    reportSchedulerRun(`end-access`, { ok: false, durationMs: performance.now() - startMs, error: String(err) })
    console.error(`[end-access] retry failed:`, err)
  } finally {
    running = false
  }
}

let started = false
export function startEndAccessRetry(): void {
  if (started) return
  started = true
  setInterval(() => void tick(), EVERY_MS)
}
