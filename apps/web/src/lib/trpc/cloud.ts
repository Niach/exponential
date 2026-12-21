import { z } from "zod"
import { and, desc, eq, gt, isNull, lte, or } from "drizzle-orm"
import { hoursUsedUp, type CloudTier } from "@exp/domain-contract/cloud-device"
import { router, authedProcedure, generateTxId, standingProcedure } from "@/lib/trpc"
import { assertSignedIn } from "@/lib/auth/api-key-kind"
import { cloudEntitlements } from "@/db/schema"
import { currentUsage, runCloudAction, sqlCloudStore, type CloudActionInput } from "@/lib/cloud/devices"
import { kickCloudScheduler } from "@/lib/cloud/scheduler"
import { starterTeamFor } from "@/lib/cloud/starter"
import { CLOUD_DEVICE_COLUMNS } from "@/lib/shape-columns"

// #EXP-2363 (fixtures/cloud-device.json): the member's cloud device. The row
// itself syncs (the `cloud_devices` shape); this router is its actions and
// the one server-only read the create card needs (the plan). Every refusal
// is the fixture's (`refusals`: its tRPC code and copy), decided by the TS
// reference in `runCloudAction`. An action writes the next state and an
// `action` event row; the scheduler (#EXP-2366, lib/cloud/scheduler.ts),
// kicked once it committed, converges the VM.

type DbRow = Record<string, unknown>
const camel = (column: string) => column.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase())

/** The synced wire shape (the shape's allowlist, camelCased): the server's
 *  columns (host, flags, vm state, share mirror) never leave. */
export function cloudDeviceWire(row: DbRow): DbRow {
  return Object.fromEntries(CLOUD_DEVICE_COLUMNS.map((column) => [camel(column), row[camel(column)]]))
}

const idInput = z.object({ id: z.string().uuid() })

const act = (action: Exclude<CloudActionInput[`action`], `create`>) =>
  standingProcedure.input(idInput).mutation(async ({ ctx, input }) => {
    if (action === `reset`) await assertSignedIn(ctx.db, ctx.session, `cloud.reset`)
    const done = await ctx.db.transaction(async (tx) => {
      const { device } = await runCloudAction(sqlCloudStore(tx), {
        action,
        callerId: ctx.session.user.id,
        id: input.id,
      })
      return { device: cloudDeviceWire(device), txId: await generateTxId(tx) }
    })
    kickCloudScheduler()
    return done
  })

export const cloudRouter = router({
  /** The caller's plan and hours (server-only), plus their device if any. */
  status: authedProcedure.query(async ({ ctx }) => {
    const now = new Date()
    const userId = ctx.session.user.id
    return ctx.db.transaction(async (tx) => {
      const store = sqlCloudStore(tx, now)
      const [entitlement] = await tx
        .select({
          tier: cloudEntitlements.tier,
          source: cloudEntitlements.source,
          endsAt: cloudEntitlements.endsAt,
        })
        .from(cloudEntitlements)
        .where(
          and(
            eq(cloudEntitlements.userId, userId),
            isNull(cloudEntitlements.revokedAt),
            lte(cloudEntitlements.startsAt, now),
            or(isNull(cloudEntitlements.endsAt), gt(cloudEntitlements.endsAt, now))
          )
        )
        // `m` sorts after `s`: the highest tier first.
        .orderBy(desc(cloudEntitlements.tier))
        .limit(1)
      const device = await store.liveDeviceOf(userId, false)
      const usage = currentUsage(await store.usage(userId), now)
      const tier = (device?.tier ?? entitlement?.tier ?? `s`) as CloudTier
      return {
        entitlement: entitlement ?? null,
        device: device ? cloudDeviceWire(device) : null,
        periodEnd: usage.periodEnd,
        activeSeconds: usage.activeSeconds,
        hoursUsedUp: hoursUsedUp(tier, usage.activeSeconds),
      }
    })
  }),

  /** Create the caller's cloud device on their plan's tier (Queued when no
   *  host has room: a create never refuses for capacity). */
  //  #EXP-2372: `teamId` = the team the card was shown in; its owner gets
  //  the starter repository (`exp://<team>/hello`) cloned on the device.
  create: standingProcedure
    .input(z.object({ teamId: z.string().uuid().nullable().optional() }).optional())
    .mutation(async ({ ctx, input }) => {
    await assertSignedIn(ctx.db, ctx.session, `cloud.create`)
    const done = await ctx.db.transaction(async (tx) => {
      const starterTeamId = await starterTeamFor(tx, ctx.session.user.id, input?.teamId)
      // The guest's install token is minted again at dispatch (scheduler).
      const { device, queued } = await runCloudAction(sqlCloudStore(tx), {
        action: `create`,
        callerId: ctx.session.user.id,
        starterTeamId,
      })
      return { device: cloudDeviceWire(device), queued, txId: await generateTxId(tx) }
    })
    kickCloudScheduler()
    return done
  }),
  suspend: act(`suspend`),
  restart: act(`restart`),
  reset: act(`reset`),
  delete: act(`delete`),
})
