import { isCloudInstance } from "@/lib/bootstrap-cloud"
import { getPlanLimits, getTeamPlan } from "@/lib/billing"
import { TtlPromiseCache } from "@/lib/ttl-promise-cache"
import {
  getWidgetRateLimiters,
  TokenBucketLimiter,
  type RateLimitResult,
} from "@/lib/widget/rate-limit"

// Widget submit gate (EXP-459). Self-hosted keeps the classic env-tunable
// per-key bucket untouched (EXP-364: limits exist only on cloud). Cloud
// replaces it with a per-TEAM bucket (60/h, an abuse guard since #EXP-2251;
// an admin `unlimited` override lifts it). The per-IP abuse bucket in the
// submit route stays global either way.
//
// Lives in its own module so rate-limit.ts stays pure (billing.ts pulls in
// the db connection at import time).

type TeamPlan = Awaited<ReturnType<typeof getTeamPlan>>

// A rejected lookup is evicted on settle by TtlPromiseCache, so a transient
// DB error never poisons the cache; the route surfaces it as its usual 500.
let teamPlanCache: TtlPromiseCache<TeamPlan> | null = null

// One shared limiter works because free is the only tier with a finite
// ceiling — revisit if PLAN_LIMITS ever grows a second finite rate.
let freeTeamLimiter: TokenBucketLimiter | null = null

function getTeamPlanCached(teamId: string): Promise<TeamPlan> {
  teamPlanCache ??= new TtlPromiseCache<TeamPlan>({
    ttlMs: 30_000,
    maxEntries: 5_000,
  })
  return teamPlanCache.get(teamId, () => getTeamPlan(teamId))
}

export async function takeWidgetSubmitToken(
  config: { publicKey: string; teamId: string },
  nowMs = Date.now()
): Promise<RateLimitResult> {
  if (!isCloudInstance()) {
    return getWidgetRateLimiters().perKeyLimiter.tryTake(
      `key:${config.publicKey}`,
      nowMs
    )
  }

  const { limits } = await getTeamPlanCached(config.teamId)
  if (limits.widgetSubmissionsPerHour === Infinity) return { ok: true }

  freeTeamLimiter ??= new TokenBucketLimiter({
    // Same burst as the per-IP bucket (NEW-19): the shared team bucket must
    // not cut one reporter's run of 20 short.
    capacity: 20,
    refillPerHour: getPlanLimits(`free`).widgetSubmissionsPerHour,
  })
  return freeTeamLimiter.tryTake(`team:${config.teamId}`, nowMs)
}

export function resetWidgetSubmitLimitStateForTest(): void {
  teamPlanCache = null
  freeTeamLimiter = null
}
