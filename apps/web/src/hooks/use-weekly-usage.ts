// #EXP-2370: the composer's weekly-limit view (weekly-usage.json) for one
// session: `billing.weeklyUsage` (a stub until the gateway meters usage,
// #EXP-2287), polled once a minute while the composer is mounted and again
// whenever `refreshKey` changes (the usage overlay opening). Null = nothing
// draws: no feed, a failed fetch, no figures.
import { useEffect, useMemo, useState } from "react"
import {
  weeklyUsageView,
  type WeeklyUsageFeed,
  type WeeklyUsageView,
} from "@exp/domain-contract/weekly-usage"
import { SKIP_ERROR_TOAST } from "@/lib/action-error"
import { trpc } from "@/lib/trpc-client"
import { useNow } from "@/hooks/use-now"

const POLL_MS = 60_000

export function useWeeklyUsage(
  sessionId: string | null | undefined,
  refreshKey: unknown = null
): WeeklyUsageView | null {
  const [feed, setFeed] = useState<WeeklyUsageFeed | null>(null)
  const now = useNow(POLL_MS)
  useEffect(() => {
    if (!sessionId) {
      setFeed(null)
      return
    }
    let cancelled = false
    const load = async () => {
      try {
        const next = await trpc.billing.weeklyUsage.query({ sessionId }, SKIP_ERROR_TOAST)
        if (!cancelled) setFeed((next as WeeklyUsageFeed | null) ?? null)
      } catch {
        if (!cancelled) setFeed(null)
      }
    }
    void load()
    const timer = setInterval(() => void load(), POLL_MS)
    return () => {
      cancelled = true
      clearInterval(timer)
    }
  }, [sessionId, refreshKey])
  return useMemo(
    () =>
      weeklyUsageView({
        now: now.toISOString(),
        utcOffsetMinutes: -now.getTimezoneOffset(),
        feed,
      }),
    [feed, now]
  )
}
