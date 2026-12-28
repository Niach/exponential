// #AOS-4: the person's ONE model per job (`fixtures/model-jobs.json` STORAGE).
// Server-only like the voice settings: read with `get`, written with
// `update`, handed to the person's computers on every heartbeat
// (devices.heartbeat `modelJobs`). A write nudges the computers that are on.

import { and, eq, gte } from "drizzle-orm"
import { z } from "zod"
import { contract } from "@exp/domain-contract"
import { clampModelJobs, type ModelJobs } from "@exp/domain-contract/model-jobs"

import type { db as Database } from "@/db/connection"
import { devices, userModelJobs } from "@/db/schema"
import { getSteerRelayConfig, relayPostNudge } from "@/lib/steer"
import { authedProcedure, router } from "@/lib/trpc"

export interface StoredModelJobs {
  jobs: ModelJobs
  updatedAt: string
}

const stored = (row: { jobs: unknown; updatedAt: Date }): StoredModelJobs => ({
  jobs: clampModelJobs(row.jobs),
  updatedAt: row.updatedAt.toISOString(),
})

const COLUMNS = { jobs: userModelJobs.jobs, updatedAt: userModelJobs.updatedAt }

/** The person's row, null when nothing was ever picked. */
export async function storedModelJobs(database: typeof Database, userId: string): Promise<StoredModelJobs | null> {
  const [row] = await database.select(COLUMNS).from(userModelJobs).where(eq(userModelJobs.userId, userId)).limit(1)
  return row ? stored(row) : null
}

/** Best effort: the computers that are on take the change over at once. */
async function nudgeComputers(database: typeof Database, userId: string): Promise<void> {
  const config = getSteerRelayConfig()
  if (!config) return
  const since = new Date(Date.now() - contract.device.onlineWindowSeconds * 1000)
  const online = await database
    .select({ deviceId: devices.deviceId })
    .from(devices)
    .where(and(eq(devices.userId, userId), gte(devices.lastSeenAt, since)))
  for (const { deviceId } of online) void relayPostNudge(config, userId, deviceId).catch(() => {})
}

export const modelJobsRouter = router({
  get: authedProcedure.query(({ ctx }) => storedModelJobs(ctx.db, ctx.session.user.id)),

  // `jobs` holds only what changes; the other jobs stay. Clamped, never
  // refused. `expectedUpdatedAt` comes from a computer's push alone.
  update: authedProcedure
    .input(
      z.object({
        jobs: z.record(z.string().max(32), z.unknown()),
        expectedUpdatedAt: z.string().datetime().nullable().optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const userId = ctx.session.user.id
      const changes = clampModelJobs(input.jobs)
      const written = await ctx.db.transaction(async (tx) => {
        const read = () => tx.select(COLUMNS).from(userModelJobs).where(eq(userModelJobs.userId, userId)).for(`update`)
        let [row] = await read()
        const moved = () =>
          input.expectedUpdatedAt !== undefined && input.expectedUpdatedAt !== (row?.updatedAt.toISOString() ?? null)
        if (moved()) return { conflict: true, current: row ? stored(row) : null }
        // An untouched computer has nothing to say: no row from it.
        if (Object.keys(changes).length === 0) return { conflict: false, current: row ? stored(row) : null }
        if (!row) {
          const [made] = await tx
            .insert(userModelJobs)
            .values({ userId, jobs: changes })
            .onConflictDoNothing()
            .returning(COLUMNS)
          if (made) return { conflict: false, current: stored(made) }
          // Another writer made it first.
          ;[row] = await read()
          if (moved()) return { conflict: true, current: row ? stored(row) : null }
        }
        const [next] = await tx
          .update(userModelJobs)
          .set({ jobs: { ...clampModelJobs(row?.jobs), ...changes }, updatedAt: new Date() })
          .where(eq(userModelJobs.userId, userId))
          .returning(COLUMNS)
        return { conflict: false, current: next ? stored(next) : null }
      })
      if (!written.conflict) await nudgeComputers(ctx.db, userId).catch(() => {})
      return written
    }),
})
