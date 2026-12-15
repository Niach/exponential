import { z } from "zod"
import { router, authedProcedure } from "@/lib/trpc"
import {
  countTeamWidgetSubmissionsLastHour,
  getTeamPlan,
  getTeamUsage,
  type PlanTier,
} from "@/lib/billing"
import { isCloudInstance } from "@/lib/bootstrap-cloud"
import { resolveTeamAccess } from "@/lib/team-membership"
import { weeklyUsageStub } from "@/lib/weekly-usage-stub"

// #EXP-2251: nothing is sold any more. `teamPlan` is the team's limits and
// usage (the Storage meter, the app-records count); the name and shape stay
// so older desktop and native builds keep reading it. `plan` is `free` on the
// cloud or `unlimited` (self-hosted, admin override); `subscription` is
// always null.
export const billingRouter = router({
  teamPlan: authedProcedure
    .input(z.object({ teamId: z.string().uuid() }))
    .query(async ({ ctx, input }) => {
      if (!isCloudInstance()) {
        return {
          plan: `unlimited` as PlanTier,
          limits: {
            seats: Infinity,
            storageMb: Infinity,
            widgetConfigs: Infinity,
            widgetSubmissionsPerHour: Infinity,
            appRecords: Infinity,
          },
          usage: {
            members: 0,
            storageMb: 0,
            widgetConfigs: 0,
            widgetSubmissionsLastHour: 0,
            storage: { attachmentsBytes: 0, ciLogsBytes: 0, repos: [] },
          },
          subscription: null,
        }
      }

      // Only someone who can read the team may see its limits/usage.
      await resolveTeamAccess(ctx.session.user.id, input.teamId)

      const [planData, usage, widgetSubmissionsLastHour] = await Promise.all([
        getTeamPlan(input.teamId),
        getTeamUsage(input.teamId),
        countTeamWidgetSubmissionsLastHour(input.teamId),
      ])

      return {
        ...planData,
        usage: { ...usage, widgetSubmissionsLastHour },
        subscription: null,
      }
    }),
  // #EXP-2370: the Exponential AI account's weekly figures for a session's
  // composer (weekly-usage.json). A STUB until the gateway meters usage
  // (#EXP-2287): null unless `USAGE_WEEKLY_STUB` names a fixture preset.
  weeklyUsage: authedProcedure
    .input(z.object({ sessionId: z.string().uuid().optional() }))
    .query(() => weeklyUsageStub(process.env.USAGE_WEEKLY_STUB, new Date())),
})
