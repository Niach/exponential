// #EXP-2370: the `billing.weeklyUsage` feed until the gateway meters real
// usage (#EXP-2287). `USAGE_WEEKLY_STUB` names one of weekly-usage.json's
// `stubs`; the preset's figures are stamped as counted in the CURRENT window,
// so the bar reads the same any day of the week. Unset or unknown = null
// (nothing draws: no session runs on the Exponential AI account yet).
import {
  WEEKLY_USAGE,
  weeklyWindow,
  type WeeklyUsageFeed,
} from "@exp/domain-contract/weekly-usage"

export function weeklyUsageStub(preset: string | undefined, now: Date): WeeklyUsageFeed | null {
  if (!preset) return null
  const stubs = WEEKLY_USAGE.stubs as Record<string, WeeklyUsageFeed>
  const feed = Object.hasOwn(stubs, preset) ? stubs[preset] : undefined
  if (!feed || !feed.usage) return null
  const window = weeklyWindow(feed.periodStart, now.toISOString())
  return {
    ...feed,
    usage: { ...feed.usage, windowStart: new Date(window.start).toISOString() },
  }
}
